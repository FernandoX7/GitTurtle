use super::*;
use crate::native_accessibility::LiveRegion as _;
use gpui_kit::prelude::FluentBuilder;
use std::cell::RefCell;

impl GitTurtle {
    /// The page's one return action: Projects at root History, otherwise a
    /// Back arrow naming its destination in its accessible name and tooltip.
    /// `labelled`, in the full header's slot, it reads "Projects" or "Back"
    /// and fills the slot, the labelled Projects' width, with its icon and
    /// label at the slot's leading edge, so Back's hit area, hover and
    /// pressed fill and focus ring span the whole slot rather than leave
    /// empty room before the turtle.
    pub(super) fn render_back_button(&self, labelled: bool, cx: &mut Context<Self>) -> Button {
        /// Back's shortcut as its tooltip ends with it, formatted once.
        static SHORTCUT: std::sync::LazyLock<SharedString> =
            std::sync::LazyLock::new(|| format!("{}[", primary_label()).into());
        let back_label = self.back_label();
        let back_to_projects = back_label == "Back to Projects";
        button(
            "page-back",
            match (labelled, back_to_projects) {
                (false, _) => "",
                (true, true) => "Projects",
                (true, false) => "Back",
            },
            if back_to_projects {
                "folder"
            } else {
                "arrow-left"
            },
            false,
        )
        .debug_selector(|| "page-back".into())
        .accessibility_label(back_label)
        // History's Back opens Projects, which a running write refuses
        // (`projects_refusal`); once it looks refused, its tooltip says why.
        .map(|back| {
            self.refusing_with_reason(
                back,
                "page-back",
                self.projects_refusal().0 && self.mode == WorkspaceMode::History,
                |app| crate::workspace::WaitingTooltip {
                    name: app.back_label().into(),
                    shortcut: Some(SHORTCUT.clone()),
                    dimmed: app.projects_refusal().1 && app.mode == WorkspaceMode::History,
                },
                cx,
            )
        })
        .when(labelled, |back| back.w_full())
        // The kit centres a Button's content: the shorter "Back" keeps the
        // leading edge "Projects" takes, and the rest of the slot trails it.
        .when(labelled && !back_to_projects, |back| {
            back.child(div().debug_selector(|| "page-back-room".into()).flex_1())
        })
        .on_click(cx.listener(|this, _, window, cx| this.navigate_back(window, cx)))
    }

    /// The repository's name, or the app's before one opens.
    pub(super) fn repository_name(&self) -> String {
        self.repository
            .as_ref()
            .map(|repo| self.project_name(repo.path()))
            .unwrap_or("GitTurtle".into())
    }

    /// The repository's path as the header's identity reads it, or the
    /// app's line before one opens.
    pub(super) fn repository_path_line(&self) -> String {
        self.path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or("A clearer view of your code".into())
    }

    /// The repository's name and path as the header shows them in `room`,
    /// each line elided in its middle as macOS elides one, so the part that
    /// tells two tabs apart stays: the name keeping its start and its end
    /// around "…" ("sysp…mod", [`name_middle`]), and the path its top
    /// directory and its last component ("/tmp/…/compact"), never its last
    /// component alone ([`location_tail`]),
    /// each measured in its own font as it is laid out on the window's
    /// device pixels. Their whole text stays the heading's accessible name
    /// and its tooltip ([`Self::repository_heading`]). Kept for each text,
    /// room, font, size and scale factor drawn lately, so a steady frame
    /// shapes nothing; it finds what it kept by what the texts are made of,
    /// borrowed, so it allocates nothing either: built as owned strings to
    /// look up, the name and the path line were two allocations a frame.
    /// (Decided 2026-11-02: both ended in an ellipsis,
    /// "/tmp/gitturtle-evi…" and "sysprev…" for "sysprev-mod", cutting
    /// what told two tabs apart.)
    pub(super) fn shown_identity(&self, room: Pixels, window: &Window) -> ShownIdentity {
        #[cfg(test)]
        let before = crate::test_support::allocations();
        let line = LineKey::current(window);
        let (scale, room_bits) = (window.scale_factor().to_bits(), f32::from(room).to_bits());
        let repository = self.repository.as_ref().map(|repo| repo.path());
        let named = repository
            .and_then(|path| self.project_names.get(path))
            .map(String::as_str);
        let path = self.path.as_deref();
        let shown = HEADER_IDENTITY.with_borrow_mut(|cache| {
            cache
                .get_where(
                    |kept| {
                        kept.line == line
                            && kept.scale == scale
                            && kept.room == room_bits
                            && kept.repository.as_deref() == repository
                            && kept.named.as_deref() == named
                            && kept.path.as_deref() == path
                    },
                    || IdentityKey {
                        line: line.clone(),
                        scale,
                        room: room_bits,
                        repository: repository.map(std::path::Path::to_path_buf),
                        named: named.map(str::to_owned),
                        path: path.map(std::path::Path::to_path_buf),
                    },
                    |_| {
                        #[cfg(test)]
                        IDENTITY_LOOKUPS.with(|counted| {
                            let (lookups, measured, allocations) = counted.get();
                            counted.set((lookups, measured + 1, allocations));
                        });
                        let width = |size: f32, weight: FontWeight| {
                            move |text: &str| {
                                laid_out_text_width(
                                    shaped_width(text, appearance::ui_text(size), weight, window),
                                    window,
                                )
                            }
                        };
                        let whole = self.repository_name();
                        let name = name_middle(&whole, room, &width(14., FontWeight::SEMIBOLD));
                        ShownIdentity {
                            name_elided: name != whole,
                            name: name.into(),
                            path: location_tail(
                                &self.repository_path_line(),
                                room,
                                width(11., FontWeight::NORMAL),
                            )
                            .into(),
                        }
                    },
                )
                .clone()
        });
        #[cfg(test)]
        IDENTITY_LOOKUPS.with(|counted| {
            let (lookups, measured, allocations) = counted.get();
            let made = crate::test_support::allocations() - before;
            counted.set((lookups + 1, measured, allocations + made));
        });
        shown
    }

    /// The header's repository identity, named with its path for assistive
    /// technology and in its tooltip, as the chrome's kept `labels` have
    /// them ([`Self::heading_text`]).
    pub(super) fn repository_heading(
        &self,
        labels: &ChromeLabels,
    ) -> native_accessibility::StaticText<Stateful<Div>> {
        let identity = labels.heading_tooltip.clone();
        note_control_tooltip(&"repository-heading".into(), &identity);
        native_accessibility::static_text(
            div()
                .id("repository-heading")
                .debug_selector(|| "repository-heading".into()),
            labels.heading.clone(),
        )
        .tooltip(move |window, cx| Tooltip::new(identity.clone()).build(window, cx))
    }

    /// The repository heading's accessible name, the repository's name with
    /// the window's path, and its tooltip, those two on their own lines, or
    /// the app's name before a repository opens.
    pub(super) fn heading_text(&self) -> (String, String) {
        #[cfg(test)]
        CHROME_LABELS_FORMATTED.with(|formatted| formatted.set(formatted.get() + 1));
        let heading = format!(
            "Repository {}. {}",
            self.repository
                .as_ref()
                .map(|repo| self.project_name(repo.path()))
                .unwrap_or_default(),
            self.path
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
        );
        let tooltip = self
            .path
            .as_ref()
            .map(|path| format!("{}\n{}", self.project_name(path), path.display()))
            .unwrap_or_else(|| "GitTurtle".into());
        (heading, tooltip)
    }

    /// The Changes mode's name with its working-file count, as its tab and
    /// its compact toggle's accessible name read it; the header draws the
    /// copy the chrome keeps ([`ChromeLabels`]).
    pub(crate) fn changes_label(&self) -> String {
        #[cfg(test)]
        CHROME_LABELS_FORMATTED.with(|formatted| formatted.set(formatted.get() + 1));
        self.header_status()
            .map(|status| {
                if status.entries.is_empty() {
                    "Changes".into()
                } else {
                    format!("Changes · {}", status.entries.len())
                }
            })
            .unwrap_or_else(|| "Changes".into())
    }

    /// A running operation's progress, with its repository where `named`;
    /// its tooltip and accessible name always name the repository's path.
    /// In the header it is the 11 pt label within its limit; in the status
    /// bar (`bar`) it takes the status line's text and room.
    pub(super) fn render_operation_progress(
        &self,
        label: &str,
        named: bool,
        bar: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let progress = self
            .operation_progress()
            .unwrap_or_else(|| label.to_owned());
        let description = format!(
            "{}{}",
            progress,
            self.operation_repository
                .as_ref()
                .map_or(String::new(), |path| format!(" in {}", path.display()))
        );
        div()
            .id("operation-progress")
            .debug_selector(|| "operation-progress".into())
            .role(Role::Status)
            .aria_label(description.clone())
            .tooltip(move |window, cx| Tooltip::new(description.clone()).build(window, cx))
            .live_region(gpui::accesskit::Live::Off, false)
            .min_w_0()
            .when(!bar, |progress| {
                progress
                    .max_w(appearance::ui_size(OPERATION_PROGRESS_WIDTH))
                    .text_size(appearance::ui_text(11.))
            })
            .truncate()
            .text_color(rgb(p.accent))
            .child(if named {
                self.operation_text(&progress)
            } else {
                progress
            })
            .into_any_element()
    }

    /// The progress label's text: `progress`, and the write's repository
    /// where it has one.
    pub(super) fn operation_text(&self, progress: &str) -> String {
        progress.to_owned()
            + &self
                .operation_repository
                .as_ref()
                .map_or(String::new(), |path| {
                    format!(" · {}", self.project_name(path))
                })
    }

    /// A running write's status in the header: its progress label and
    /// Cancel, drawn at `place` in its form, in the room
    /// [`GitTurtle::operation_status_size`] gives it, the label giving way to
    /// Cancel. In the spacer, the whole spacer up to the form's most, or the
    /// compact row's `width`, they end at its trailing edge, beside the
    /// trailing controls; after those controls the status takes the row's
    /// room from the form's starting width to its most.
    pub(super) fn render_operation_status(
        &self,
        label: &str,
        layout: OperationLayout,
        width: Option<Pixels>,
        widths: &ChromeWidths,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let room = self.operation_status_size(widths, window);
        let form = layout.form;
        div()
            .debug_selector(|| "operation-status".into())
            .flex()
            .items_center()
            .gap_2()
            .h(room.height(form))
            .map(|status| match (layout.place, width) {
                (OperationPlace::Spacer, Some(width)) => {
                    status.flex_shrink_0().w(width).justify_end()
                }
                (OperationPlace::Spacer, None) => {
                    status.w_full().max_w(room.most(form)).justify_end()
                }
                (OperationPlace::After, _) => status
                    .flex_1()
                    .flex_basis(room.width(form))
                    .min_w_0()
                    .max_w(room.most(form)),
                // The status bar draws it there (`render_bar_operation`).
                (OperationPlace::StatusBar, _) => status,
            })
            .child(self.render_operation_progress(label, form.named, false, cx))
            .child(self.framed_header_control(self.render_operation_cancel(form.icon, window, cx)))
            .into_any_element()
    }

    pub(super) fn render_projects_button(&self, cx: &mut Context<Self>) -> Button {
        /// Projects' shortcut as its tooltip ends with it, formatted once.
        static SHORTCUT: std::sync::LazyLock<SharedString> =
            std::sync::LazyLock::new(|| shortcuts::label(shortcuts::ShortcutId::Projects).into());
        button("projects", "", "folder", false)
            .debug_selector(|| "projects".into())
            .accessibility_label("Projects")
            // `show_projects` refuses while a write runs, since every action
            // Projects offers starts another operation (`projects_refusal`);
            // once the button looks refused, its tooltip says why.
            .map(|projects| {
                self.refusing_with_reason(
                    projects,
                    "projects",
                    self.projects_refusal().0,
                    |app| crate::workspace::WaitingTooltip {
                        name: "Open Projects".into(),
                        shortcut: Some(SHORTCUT.clone()),
                        dimmed: app.projects_refusal().1,
                    },
                    cx,
                )
            })
            .on_click(cx.listener(|this, _, window, cx| this.show_projects(window, cx)))
    }

    pub(super) fn render_settings_button(&self, cx: &mut Context<Self>) -> Button {
        /// Settings' tooltip, with its shortcut, formatted once.
        static TOOLTIP: std::sync::LazyLock<SharedString> =
            std::sync::LazyLock::new(|| format!("Settings · {},", primary_label()).into());
        button("settings", "", "settings", false)
            .debug_selector(|| "settings".into())
            .accessibility_label("Settings")
            .tooltip(TOOLTIP.clone())
            .on_click(cx.listener(|this, _, window, cx| this.show_settings(window, cx)))
    }

    /// The header's compact row (`Chrome::Compact`): the return action, the
    /// turtle where it fits, the repository's name alone (its path stays in
    /// the tooltip and accessible name) at its own width up to `name`,
    /// History and Changes as icon toggles, the Changes count as a badge on
    /// its icon, Pull requests as "PRs", then, at the trailing edge,
    /// Projects, the profile and Settings, every control 28 px. `name` is
    /// what the row leaves the name with the Projects slot counted in every
    /// mode, so the toggles keep their place when Projects joins the
    /// trailing controls outside History. The same controls in the same
    /// order as the full header, each with its action, its accessible name
    /// and a tooltip that leads with that name. The row keeps the room a
    /// focused control's ring takes above and below it and draws no bottom
    /// rule: the action bar's compact row follows it on the same surface. A
    /// running write's status goes before the trailing controls where the
    /// name leaves it room, and to the status bar elsewhere, as the frame's
    /// `plan` has it ([`GitTurtle::compact_operation_place`]), so nothing on
    /// the row moves.
    pub(super) fn render_compact_header(
        &self,
        turtle: bool,
        name: Pixels,
        plan: HeaderPlan,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        /// History's tooltip, with its shortcut, formatted once.
        static HISTORY_TOOLTIP: std::sync::LazyLock<SharedString> =
            std::sync::LazyLock::new(|| format!("History · {}1", primary_label()).into());
        let p = palette(cx);
        let (widths, labels) = self.kept_chrome(window, |widths, labels| (*widths, labels.clone()));
        let place = plan.operation;
        let before = self
            .operation_shown()
            .filter(|_| place.place == OperationPlace::Spacer)
            .map(|label| {
                self.render_operation_status(label, place, plan.width, &widths, window, cx)
            });
        let back_to_projects = self.back_label() == "Back to Projects";
        let ring = appearance::button_ring_room(cx);
        // The name alone, elided in its middle to its room, which it then
        // takes whole, as the end-elided name did, so the toggles after it
        // stand where they stood.
        let ShownIdentity {
            name: shown,
            name_elided: elided,
            ..
        } = self.shown_identity(name, window);
        #[cfg(test)]
        HEADER_SHOWN
            .with(|kept| *kept.borrow_mut() = Some((shown.clone(), SharedString::default())));
        let history = self.mode != WorkspaceMode::Working;
        let count = self
            .header_status()
            .map_or(0, |status| status.entries.len());
        div()
            .debug_selector(|| "repository-header".into())
            .flex_shrink_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .pt(ring)
            .pb(ring)
            .bg(rgb(p.panel))
            .child(self.framed_header_control(self.render_back_button(false, cx)))
            .when(turtle, |header| {
                header.child(app_icon(f32::from(appearance::ui_size(28.))))
            })
            .child(
                self.header_control(self.repository_heading(&labels))
                    .min_w_0()
                    .max_w(name)
                    .when(elided, |heading| heading.w(name))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_middle()
                    .text_size(appearance::ui_text(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(shown),
            )
            .when(self.repository.is_some(), |header| {
                header
                    .child(
                        self.header_control(div())
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_0p5()
                            .rounded(appearance::ui_size(7.))
                            .bg(rgb(p.subtle))
                            .child(
                                mark_selected_mode(
                                    compact_control_name(
                                        button("history-tab", "", "commit", history),
                                        "history-tab",
                                        "History",
                                    ),
                                    history,
                                    crate::ICON_INSET,
                                    "mode-tab-selected-bar",
                                    p.accent,
                                )
                                .debug_selector(|| "history-tab".into())
                                .toggled(history)
                                .tooltip(HISTORY_TOOLTIP.clone())
                                .on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.show_history(window, cx)
                                    }),
                                ),
                            )
                            .child(
                                div()
                                    .relative()
                                    .group(CHANGES_TOGGLE)
                                    .child(
                                        mark_selected_mode(
                                            compact_control_label(
                                                button("changes-tab", "", "changes", !history),
                                                "changes-tab",
                                                labels.changes.clone(),
                                            ),
                                            !history,
                                            crate::ICON_INSET,
                                            "mode-tab-selected-bar",
                                            p.accent,
                                        )
                                        .debug_selector(|| "changes-tab".into())
                                        .toggled(!history)
                                        .tooltip({
                                            note_control_tooltip(
                                                &"changes-tab".into(),
                                                &labels.changes_tooltip,
                                            );
                                            labels.changes_tooltip.clone()
                                        })
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.show_working(window, cx)
                                            }),
                                        ),
                                    )
                                    // The count the full tab reads, as a badge
                                    // on the icon's corner; the toggle's name
                                    // already says it.
                                    .when(count > 0, |toggle| {
                                        toggle.child(changes_badge(
                                            labels.changes_badge.clone(),
                                            !history,
                                            p,
                                        ))
                                    }),
                            ),
                    )
                    .child(
                        compact_control_name(
                            button("pull-requests", COMPACT_PULL_REQUESTS, "", false),
                            "pull-requests",
                            "Pull requests",
                        )
                        .debug_selector(|| "pull-requests".into())
                        .track_focus(&self.pull_requests_focus)
                        // Refused while the panel cannot open, saying why
                        // and still answering a press; a cancelled read
                        // still draining does not stop it
                        // (`GitTurtle::github_open_refusal`).
                        .map(|open| self.refusing_pull_requests(open, true, cx))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_github_from_header(window, cx)
                        })),
                    )
            })
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(before)
                    .when(!back_to_projects, |trailing| {
                        trailing.child(self.framed_header_control(self.render_projects_button(cx)))
                    })
                    .child(self.framed_header_control(self.render_profile_button(true, true, cx)))
                    .child(self.framed_header_control(self.render_settings_button(cx))),
            )
            .into_any_element()
    }

    /// The repository header in `chrome`'s form. The full form's `narrow`
    /// drops the Projects and profile labels, keeping their icons, tooltips
    /// and accessible names. Its return action takes one slot in every
    /// mode, as wide as the labelled Projects where that shows and filled by
    /// the labelled Back outside History's root, so Back leaves the turtle,
    /// the name and the toggles after it in place. Where the trailing
    /// controls take a row of their own ([`Trailing::OwnRow`]) the profile
    /// and Settings lead it in every mode and Projects follows them. A
    /// Repository frame brings the `plan` it worked out for its header
    /// ([`GitTurtle::header_plan`]).
    pub(super) fn render_header(
        &self,
        chrome: Chrome,
        plan: Option<HeaderPlan>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let compact = match (chrome, plan) {
            (
                Chrome::Compact {
                    app_icon: turtle,
                    name,
                },
                Some(plan),
            ) if self.page == AppPage::Repository => {
                return self.render_compact_header(turtle, name, plan, window, cx);
            }
            (Chrome::Compact { .. }, _) => false,
            (Chrome::Full { narrow }, _) => narrow,
        };
        let p = palette(cx);
        let back_label = self.back_label();
        let back_to_projects = back_label == "Back to Projects";
        if self.page == AppPage::Settings {
            return div()
                .min_h(appearance::ui_size(48.))
                .px_3()
                .py_1p5()
                .flex()
                .items_center()
                .gap_3()
                .bg(rgb(p.panel))
                .border_b_1()
                .border_color(rgb(p.border))
                .child(
                    noted_tooltip(
                        button("page-back", "", "arrow-left", false)
                            .accessibility_label(back_label),
                        "page-back",
                        settings_back_tooltip(back_label),
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.return_from_page(window, cx))),
                )
                .child(app_icon(f32::from(appearance::ui_size(28.))))
                .child(
                    div()
                        .text_size(appearance::ui_text(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Settings"),
                )
                .into_any_element();
        }
        // The return slot is the labelled Projects' width outside `compact`.
        let (widths, labels) = self.kept_chrome(window, |widths, labels| (*widths, labels.clone()));
        let plan = plan.unwrap_or_else(|| self.header_plan(chrome, window));
        // Each line inside the identity, short of the pixel its own middle
        // elision keeps as a guard ([`ellipsis_middle`]).
        let ShownIdentity { name, path, .. } =
            self.shown_identity(plan.identity - px(ELLIPSIS_SLACK), window);
        #[cfg(test)]
        HEADER_SHOWN.with(|shown| *shown.borrow_mut() = Some((name.clone(), path.clone())));
        let (trailing, slot) = plan.full.unwrap_or((Trailing::Shared, false));
        let place = plan.operation;
        let own_row = trailing != Trailing::Shared;
        // A running write's status, in the spacer or after the trailing
        // controls, wherever it moves nothing; elsewhere the status bar
        // draws it.
        let status = self
            .operation_shown()
            .filter(|_| place.place != OperationPlace::StatusBar)
            .map(|label| self.render_operation_status(label, place, None, &widths, window, cx));
        let (spaced, after) = if place.place == OperationPlace::Spacer {
            (status, None)
        } else {
            (None, status)
        };
        div()
            .debug_selector(|| "repository-header".into())
            .min_h(appearance::ui_size(48.))
            .py_1p5()
            .flex_wrap()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .bg(rgb(p.panel))
            .border_b_1()
            .border_color(rgb(p.border))
            .child(
                self.header_control(div())
                    .flex_shrink_0()
                    .when(!compact, |slot| {
                        slot.w(self.labelled_width(widths.projects, true, window))
                    })
                    .child(self.render_back_button(!compact, cx)),
            )
            .child(app_icon(f32::from(appearance::ui_size(28.))))
            .child(
                self.header_control(self.repository_heading(&labels))
                    .flex_1()
                    .max_w(appearance::ui_size(200.))
                    .min_w(appearance::ui_size(100.))
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        ellipsis_middle(div().debug_selector(|| "repository-name".into()))
                            .text_size(appearance::ui_text(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name),
                    )
                    .child(
                        ellipsis_middle(div().debug_selector(|| "repository-path".into()))
                            .text_size(appearance::ui_text(11.))
                            .text_color(rgb(p.muted))
                            .child(path),
                    ),
            )
            .when(self.repository.is_some(), |header| {
                header
                    .child(
                        self.header_control(div())
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_0p5()
                            .p_0p5()
                            .rounded(appearance::ui_size(9.))
                            .bg(rgb(p.subtle))
                            .child(
                                mark_selected_mode(
                                    button(
                                        "history-tab",
                                        "History",
                                        "",
                                        self.mode != WorkspaceMode::Working,
                                    ),
                                    self.mode != WorkspaceMode::Working,
                                    crate::LABEL_INSET,
                                    "mode-tab-selected-bar",
                                    p.accent,
                                )
                                .debug_selector(|| "history-tab".into())
                                .toggled(self.mode != WorkspaceMode::Working)
                                .on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.show_history(window, cx)
                                    }),
                                ),
                            )
                            .child(
                                mark_selected_mode(
                                    button(
                                        "changes-tab",
                                        labels.changes.clone(),
                                        "",
                                        self.mode == WorkspaceMode::Working,
                                    ),
                                    self.mode == WorkspaceMode::Working,
                                    crate::LABEL_INSET,
                                    "mode-tab-selected-bar",
                                    p.accent,
                                )
                                .debug_selector(|| "changes-tab".into())
                                .toggled(self.mode == WorkspaceMode::Working)
                                .on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.show_working(window, cx)
                                    }),
                                ),
                            ),
                    )
                    .child(
                        button("pull-requests", "Pull requests", "", false)
                            .debug_selector(|| "pull-requests".into())
                            .track_focus(&self.pull_requests_focus)
                            // Refused while the panel cannot open, saying
                            // why and still answering a press; a cancelled
                            // read still draining does not stop it
                            // (`GitTurtle::github_open_refusal`).
                            .map(|open| self.refusing_pull_requests(open, false, cx))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_github_from_header(window, cx)
                            })),
                    )
            })
            // The spacer holds the status at its trailing end, and lays out
            // as if it were empty: it takes no room of its own.
            .when(trailing != (Trailing::OwnRow { spacer: false }), |header| {
                header.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .justify_end()
                        .children(spaced),
                )
            })
            // History's root leaves Projects to its return action but keeps
            // its slot where that adds no row, so the name shares the same
            // room in every mode. On a row of their own the trailing
            // controls start at the header's edge with the profile and
            // Settings, and Projects follows them where it shows.
            .when(slot, |header| {
                header.child(div().flex_shrink_0().size(appearance::ui_size(28.)))
            })
            .when(!back_to_projects && !own_row, |header| {
                header.child(self.framed_header_control(self.render_projects_button(cx)))
            })
            .child(self.framed_header_control(self.render_profile_button(compact, false, cx)))
            .child(self.framed_header_control(self.render_settings_button(cx)))
            .when(!back_to_projects && own_row, |header| {
                header.child(self.framed_header_control(self.render_projects_button(cx)))
            })
            .children(after)
            .into_any_element()
    }
}

/// Below this width of the window's body ([`narrow_header`]), at the
/// interface text size, the header drops the Projects and profile labels so
/// it stays on one row.
pub(super) const COMPACT_HEADER_WIDTH: f32 = 800.;
/// Pull requests' label in the header's compact row.
const COMPACT_PULL_REQUESTS: &str = "PRs";
/// The most a running write's progress label takes in the header, at the
/// interface size, before it ends in an ellipsis.
pub(super) const OPERATION_PROGRESS_WIDTH: f32 = 180.;

/// How the repository header and the Git action bar are drawn in a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Chrome {
    /// Their full forms, each wrapping onto further rows as the width
    /// requires. `narrow`, below the scaled `COMPACT_HEADER_WIDTH`, drops the
    /// header's Projects and profile labels.
    Full { narrow: bool },
    /// One row each of 28 px controls, where the full forms would leave
    /// History less than its toolbars and three rows, or Compare less than
    /// its toolbars and three diff lines (`GitTurtle::chrome`). `app_icon` is
    /// whether the turtle fits beside the repository name, and `name` the
    /// most the name takes, the same in every mode.
    Compact { app_icon: bool, name: Pixels },
}

impl Chrome {
    pub(crate) fn is_compact(self) -> bool {
        matches!(self, Self::Compact { .. })
    }
}

/// How the Git action bar draws the ahead and behind counts, whole, and the
/// width the compact branch picker gives up to beside them
/// (`GitTurtle::sync_fit`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SyncFit {
    pub(crate) form: SyncForm,
    /// The compact picker's most width, its label ending in an ellipsis,
    /// where even the arrows alone would not fit beside its whole label.
    pub(crate) picker: Option<Pixels>,
}

/// The form the ahead and behind counts take.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum SyncForm {
    /// Each arrow beside its count and word: "↑ 0 ahead".
    Words,
    /// Each arrow beside its count alone: "↑ 0".
    Digits,
    /// The arrows alone, the counts in the tooltip and accessible name.
    Icons,
}

/// The text the full chrome lays out, other than its fixed labels, built
/// only when what it is made of changes ([`ChromeInputs`]): measured then,
/// and the part the header draws kept with its widths ([`ChromeLabels`]).
pub(super) struct ChromeText {
    labels: ChromeLabels,
    profile: String,
    branch: String,
    ahead: String,
    behind: String,
    /// The ahead and behind counts' digits alone, as the compact bar draws
    /// them where their words would cut them ([`SyncForm::Digits`]).
    ahead_count: String,
    behind_count: String,
    operation: String,
    /// The repository edge's line and its action's label, if any
    /// (`empty_state::RepositoryEdge`).
    edge: String,
    edge_short: String,
    edge_action: String,
    /// The compact bar's line and branch picker label, where an edge makes
    /// them differ from the full bar's.
    edge_compact: String,
    compact_branch: String,
    /// The repository's name, as the compact header draws it.
    name: String,
    /// The running write's own label, which its status keeps whole, and
    /// that label with its repository, as the progress label starts.
    busy: String,
    busy_named: String,
}

/// The part of [`ChromeText`] the header draws, kept with the chrome's
/// widths for what it was made of (`GitTurtle::kept_chrome`), so a frame at
/// rest draws them as they were built, each cloned without allocating (a
/// short one held inline, a longer one shared), and formats none of them:
/// the header formatted the Changes label, the compact toggle's tooltip
/// and the repository heading's accessible name and tooltip again on every
/// frame, beside the copy the chrome measured.
#[derive(Clone)]
pub(super) struct ChromeLabels {
    /// The Changes mode's name with its working-file count
    /// (`GitTurtle::changes_label`): the full tab's label and the compact
    /// toggle's accessible name.
    pub(super) changes: SharedString,
    /// The compact Changes toggle's tooltip: that name, then its shortcut.
    pub(super) changes_tooltip: SharedString,
    /// The count on the compact Changes toggle's badge
    /// ([`changes_badge_text`]), empty with no working file, where no badge
    /// is drawn.
    pub(super) changes_badge: SharedString,
    /// The repository heading's accessible name and its tooltip
    /// (`GitTurtle::repository_heading`).
    pub(super) heading: SharedString,
    pub(super) heading_tooltip: SharedString,
}

/// What [`ChromeText`] is made of, borrowed from the window's state, so a
/// render compares it with what each kept [`ChromeWidths`] was measured
/// from without building the text: the chrome built its fifteen strings at
/// every lookup, ten a frame on the repository page, only to find them
/// unchanged. The text is built and measured again only when one of these
/// changes, or the font, the sizes or the scale do
/// (`GitTurtle::chrome_widths`). Each field is everything one of the text's
/// builders reads, so a change any of them would show changes this.
#[derive(PartialEq)]
pub(super) struct ChromeInputs<'a> {
    /// The working status, once read: the count `changes_label` reads, the
    /// branch, HEAD and upstream the branch, its compact label and the
    /// edge read, the counts and the operation in progress. None on a marked
    /// tab, as `GitTurtle::header_status` reads it.
    status: Option<StatusInputs<'a>>,
    /// Whether the shown tab is marked, whose branch reads as the mark does.
    unavailable: bool,
    /// Whether the working status is not read yet, and the branch the
    /// accepted snapshot found checked out then, if any, which the branch
    /// picker names (`GitTurtle::working_status_unread`).
    reading: bool,
    unread_branch: Option<Cow<'a, str>>,
    /// Whether it is not read and no read of it runs, where the branch
    /// reads as the branch picker's does
    /// (`GitTurtle::working_status_not_read`).
    not_read: bool,
    /// Whether a remote is configured, which decides the edge with them
    /// (`RepositoryEdge::of`).
    remotes: bool,
    /// What the profile picker's label is made of
    /// (`GitTurtle::profile_label`).
    profile: crate::profiles::ProfileLabel<'a>,
    /// The repository and the running write's repository, each with the
    /// name it was given, if any (`GitTurtle::project_name`).
    repository: Option<NamedPath<'a>>,
    operation_repository: Option<NamedPath<'a>>,
    /// The window's path, with the name it was given, if any, which the
    /// repository heading's accessible name and tooltip read
    /// ([`ChromeLabels`]).
    path: Option<NamedPath<'a>>,
    /// The running write's own label.
    busy: Option<&'static str>,
}

/// The parts of the working status the chrome's text shows
/// ([`ChromeInputs`]).
#[derive(PartialEq)]
pub(super) struct StatusInputs<'a> {
    entries: usize,
    branch: Option<Cow<'a, str>>,
    head: Option<Cow<'a, str>>,
    upstream: bool,
    ahead: u64,
    behind: u64,
    operation: Option<Cow<'a, str>>,
}

/// A repository's path and the name it was given, if any, of which
/// `GitTurtle::project_name` makes the name it shows.
#[derive(PartialEq)]
pub(super) struct NamedPath<'a> {
    path: Cow<'a, std::path::Path>,
    named: Option<Cow<'a, str>>,
}

impl<'a> NamedPath<'a> {
    /// `path` with the name `names` gives it, if any.
    pub(super) fn of(path: &'a std::path::Path, names: &'a HashMap<PathBuf, String>) -> Self {
        Self {
            named: names.get(path).map(|name| Cow::Borrowed(name.as_str())),
            path: Cow::Borrowed(path),
        }
    }
}

impl ChromeInputs<'_> {
    /// These inputs as a key a cache keeps, owning what they borrowed.
    pub(super) fn owned(&self) -> ChromeInputs<'static> {
        let text = |text: &Cow<str>| Cow::Owned(String::from(&**text));
        let named = |named: &NamedPath| NamedPath {
            path: Cow::Owned(named.path.to_path_buf()),
            named: named.named.as_ref().map(text),
        };
        ChromeInputs {
            status: self.status.as_ref().map(|status| StatusInputs {
                entries: status.entries,
                branch: status.branch.as_ref().map(text),
                head: status.head.as_ref().map(text),
                upstream: status.upstream,
                ahead: status.ahead,
                behind: status.behind,
                operation: status.operation.as_ref().map(text),
            }),
            unavailable: self.unavailable,
            reading: self.reading,
            unread_branch: self.unread_branch.as_ref().map(text),
            not_read: self.not_read,
            remotes: self.remotes,
            profile: self.profile.owned(),
            repository: self.repository.as_ref().map(named),
            operation_repository: self.operation_repository.as_ref().map(named),
            path: self.path.as_ref().map(named),
            busy: self.busy,
        }
    }
}

/// The widths `ChromeText` and the chrome's fixed labels take, each as its
/// control lays it out: at its size and weight, rounded up to a whole pixel
/// and then to a whole device pixel ([`laid_out_text_width`]).
#[derive(Clone, Copy, Default)]
pub(super) struct ChromeWidths {
    pub(super) projects: Pixels,
    pub(super) history: Pixels,
    pub(super) changes: Pixels,
    pub(super) pull_requests: Pixels,
    pub(super) compact_pull_requests: Pixels,
    pub(super) profile: Pixels,
    pub(super) branch: Pixels,
    pub(super) ahead: Pixels,
    pub(super) behind: Pixels,
    pub(super) ahead_count: Pixels,
    pub(super) behind_count: Pixels,
    pub(super) edge: Pixels,
    pub(super) edge_short: Pixels,
    pub(super) edge_action: Pixels,
    pub(super) edge_compact: Pixels,
    pub(super) compact_branch: Pixels,
    pub(super) operation: Pixels,
    pub(super) fetch: Pixels,
    pub(super) pull: Pixels,
    pub(super) push: Pixels,
    pub(super) targets: Pixels,
    /// The tab strip's labelled actions (`GitTurtle::tab_strip_labels`).
    pub(super) menu: Pixels,
    pub(super) workspaces: Pixels,
    /// The wider of Cancel's two labels, which a running write's status
    /// reserves in the header ([`OperationPlace`]).
    pub(super) cancel: Pixels,
    /// The repository's name in the compact header, whose room beside it a
    /// running write's status may take ([`GitTurtle::compact_operation_place`]).
    pub(super) name: Pixels,
    /// The running write's own label, and the label with its repository.
    pub(super) busy: Pixels,
    pub(super) busy_named: Pixels,
}

impl ChromeWidths {
    pub(super) fn measure(text: &ChromeText, window: &Window) -> Self {
        #[cfg(test)]
        CHROME_MEASURED.with(|measured| measured.set(measured.get() + 1));
        let laid_out = |text: &str, size: Pixels, weight: FontWeight| {
            laid_out_text_width(shaped_width(text, size, weight, window), window)
        };
        let weight = window.text_style().font_weight;
        let regular = |text: &str, size: Pixels| laid_out(text, size, weight);
        let medium = |text: &str| laid_out(text, appearance::ui_text(12.), FontWeight::MEDIUM);
        let label = appearance::ui_text(12.);
        let small = appearance::ui_text(11.);
        Self {
            projects: regular("Projects", label),
            history: regular("History", label),
            changes: regular(&text.labels.changes, label),
            pull_requests: regular("Pull requests", label),
            compact_pull_requests: regular(COMPACT_PULL_REQUESTS, label),
            // A medium kit Button's label is the rem size.
            profile: regular(&text.profile, window.rem_size()),
            branch: medium(&text.branch),
            ahead: regular(&text.ahead, small),
            behind: regular(&text.behind, small),
            ahead_count: regular(&text.ahead_count, small),
            behind_count: regular(&text.behind_count, small),
            edge: regular(&text.edge, label),
            edge_short: regular(&text.edge_short, label),
            edge_action: regular(&text.edge_action, label),
            edge_compact: regular(&text.edge_compact, label),
            compact_branch: medium(&text.compact_branch),
            operation: regular(&text.operation, small),
            fetch: medium("Fetch"),
            pull: medium("Pull"),
            push: medium("Push"),
            targets: regular("Targets", label),
            menu: regular("Menu", label),
            workspaces: regular("Workspaces", label),
            // A small kit Button's label is 0.875 rem.
            cancel: crate::authentication::CANCEL_LABELS
                .map(|cancel| regular(cancel, window.rem_size() * 0.875))
                .into_iter()
                .fold(px(0.), Pixels::max),
            name: laid_out(&text.name, appearance::ui_text(14.), FontWeight::SEMIBOLD),
            busy: regular(&text.busy, small),
            busy_named: regular(&text.busy_named, small),
        }
    }
}

/// [`ChromeWidths`] and the [`ChromeLabels`] the header draws, by font,
/// sizes, scale factor and what the text is made of ([`ChromeInputs`]).
type ChromeWidthsCache =
    RefCell<Measured<(LineKey, u32, ChromeInputs<'static>), (ChromeWidths, ChromeLabels)>>;

thread_local! {
    /// [`ChromeWidths`] and [`ChromeLabels`] for what each chrome text was
    /// made of, and each font, sizes and scale factor, drawn lately, so the
    /// windows and text sizes drawn in turn keep their own; its widths snap
    /// to the window's device pixels.
    pub(super) static CHROME_WIDTHS: ChromeWidthsCache = const { RefCell::new(Measured::new()) };
    /// The header's repository name and path as they show in their room
    /// (`GitTurtle::shown_identity`), for each text, room, font, size and
    /// scale factor drawn lately.
    static HEADER_IDENTITY: RefCell<Measured<IdentityKey, ShownIdentity>> =
        const { RefCell::new(Measured::new()) };
}

/// What the header's repository name and path were measured from
/// (`GitTurtle::shown_identity`): the line's font and size, the scale
/// factor and the room, with the repository, the name it was given, if
/// any, and the path line's path, of which the texts are made.
#[derive(PartialEq)]
struct IdentityKey {
    line: LineKey,
    scale: u32,
    room: u32,
    repository: Option<PathBuf>,
    named: Option<String>,
    path: Option<PathBuf>,
}

/// The header's repository name and path as they show in their room
/// (`GitTurtle::shown_identity`), and whether the name was elided there.
#[derive(Clone)]
pub(super) struct ShownIdentity {
    name: SharedString,
    path: SharedString,
    name_elided: bool,
}

/// How the full header lays out its trailing controls: Projects (or History
/// root's empty slot for it), the profile and Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Trailing {
    /// After the spacer on a row with other controls: Projects, or the slot,
    /// before the profile and Settings, at the row's trailing edge.
    Shared,
    /// On a row of their own, led from the header's left edge by the profile
    /// and Settings in every mode, with Projects after them where it shows
    /// and no slot at History's root. `spacer` where the spacer stays on the
    /// row above; one that would start this row is left out, since it would
    /// push the row to the trailing edge.
    OwnRow { spacer: bool },
}

/// Where the header draws a running write's status, its progress label and
/// Cancel in one group ([`GitTurtle::render_operation_status`],
/// [`OperationStatus`]), so every control keeps its place when it appears
/// and goes: nothing it brings moves under the pointer (DESIGN.md,
/// "Selection, focus, and feedback").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OperationPlace {
    /// In the room the row leaves free before the trailing controls, at its
    /// trailing end: inside the full header's spacer, which lays out as if
    /// it were empty, where the spacer holds one of the group's forms
    /// ([`OperationForm`]); in the compact row, before Projects where the
    /// name at its whole width leaves the group that room.
    Spacer,
    /// After the trailing controls where no flexible control shares their
    /// line: on their own row ([`Trailing::OwnRow`]), or where Settings
    /// wrapped onto a line of its own past the spacer's.
    After,
    /// In the status bar, in the status line's place, where the header's
    /// rows hold not even the barest form beside their controls: the bar
    /// keeps Cancel's room beside its line wherever a write's status can
    /// come there ([`HeaderPlan::bar_room`]), so neither the header, the
    /// content nor the bar's other parts move.
    StatusBar,
}

/// Which of the repository tab strip's labelled actions keep their labels
/// ([`GitTurtle::tab_strip_labels`]); each gives way to its 28 px icon on
/// its own. Menu stands in the strip on Linux only; elsewhere `menu` stays
/// false.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct TabStripLabels {
    pub(crate) menu: bool,
    pub(crate) workspaces: bool,
}

impl TabStripLabels {
    /// The forms the strip takes as its room narrows, each label giving way
    /// once, in turn: both labels, then Menu's alone, Workspaces' wider label
    /// going first, then neither. Off Linux, where no Menu stands in the
    /// strip, the second form is the third.
    pub(crate) const ORDER: [Self; 3] = [
        Self::labelled(true, true),
        Self::labelled(true, false),
        Self::labelled(false, false),
    ];

    pub(super) const fn labelled(menu: bool, workspaces: bool) -> Self {
        Self {
            menu: menu && cfg!(target_os = "linux"),
            workspaces,
        }
    }

    /// Whether either keeps its label, as the tests ask.
    #[cfg(test)]
    pub(crate) fn any(self) -> bool {
        self.menu || self.workspaces
    }
}

/// The room `items`, wrapped as [`wrapped_rows`] wraps them, leave after the
/// last of them on its line.
fn last_line_room(items: &[(Pixels, Pixels)], room: Pixels, gap: Pixels) -> Pixels {
    let start = wrapped_rows(items, room, gap)
        .last()
        .map_or(0, |&(first, _)| first);
    let line = &items[start..];
    line.iter().fold(room, |left, &(width, _)| left - width) - gap * (line.len().max(1) - 1) as f32
}

/// The width layout gives the spacer at `spacer` among `items`, wrapped as
/// [`wrapped_rows`] wraps them: the room its line leaves, which it shares,
/// both growing alike from nothing, with the identity at `identity` where
/// that is on the line, the identity's half held within its `bounds`.
fn spacer_width(
    items: &[(Pixels, Pixels)],
    spacer: usize,
    identity: usize,
    bounds: (Pixels, Pixels),
    room: Pixels,
    gap: Pixels,
) -> Pixels {
    let firsts: Vec<usize> = wrapped_rows(items, room, gap)
        .into_iter()
        .map(|(first, _)| first)
        .collect();
    let start = firsts
        .iter()
        .copied()
        .filter(|&first| first <= spacer)
        .max()
        .unwrap_or(0);
    let end = firsts
        .iter()
        .copied()
        .find(|&first| first > spacer)
        .unwrap_or(items.len());
    let fixed = (start..end)
        .filter(|&item| item != spacer && item != identity)
        .fold(px(0.), |fixed, item| fixed + items[item].0);
    let free = room - fixed - gap * (end - start - 1) as f32;
    if (start..end).contains(&identity) {
        free - (free / 2.).max(bounds.0).min(bounds.1)
    } else {
        free
    }
}

/// The width the full header's identity, the repository's name above its
/// path, at `identity` among `items`, takes on its line as layout gives it:
/// it and the spacer, at `spacer` where it shares the line, grow alike from
/// nothing into the room the line's other items leave, the identity within
/// its `bounds`, as [`spacer_width`] gives the spacer the rest.
fn identity_width(
    items: &[(Pixels, Pixels)],
    identity: usize,
    spacer: Option<usize>,
    bounds: (Pixels, Pixels),
    room: Pixels,
    gap: Pixels,
) -> Pixels {
    let firsts: Vec<usize> = wrapped_rows(items, room, gap)
        .into_iter()
        .map(|(first, _)| first)
        .collect();
    let start = firsts
        .iter()
        .copied()
        .filter(|&first| first <= identity)
        .max()
        .unwrap_or(0);
    let end = firsts
        .iter()
        .copied()
        .find(|&first| first > identity)
        .unwrap_or(items.len());
    let shared = spacer.filter(|at| (start..end).contains(at));
    let fixed = (start..end)
        .filter(|&item| item != identity && Some(item) != shared)
        .fold(px(0.), |fixed, item| fixed + items[item].0);
    let free = room - fixed - gap * (end - start - 1) as f32;
    let share = if shared.is_some() { free / 2. } else { free };
    share.max(bounds.0).min(bounds.1)
}

/// The room a running write's status takes in the header
/// ([`GitTurtle::operation_status_size`]): the progress label as it starts,
/// the write's own label (`own`) or that label with its repository after it
/// (`named`), at most its `limit`, then Cancel, labelled (`labelled`) or its
/// 28 px icon (`icon`), each with the gap before it. Within its form the
/// label takes the room there is, a later, longer progress ending in an
/// ellipsis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct OperationStatus {
    pub(super) own: Pixels,
    pub(super) named: Pixels,
    pub(super) limit: Pixels,
    pub(super) labelled: Pixels,
    pub(super) icon: Pixels,
    /// The labelled Cancel's height and the 28 px control's, each at least
    /// the label's line.
    pub(super) heights: (Pixels, Pixels),
}

impl OperationStatus {
    /// The richest form ([`OperationForm::ORDER`]) whose starting width fits
    /// `room`, Cancel labelled only where `labelled` allows it; none where
    /// even the barest does not.
    pub(super) fn form(&self, room: Pixels, labelled: bool) -> Option<OperationForm> {
        OperationForm::ORDER
            .into_iter()
            .filter(|form| form.icon || labelled)
            .find(|&form| self.width(form) <= room)
    }

    /// The status's width as it starts in `form`: its label's text and
    /// Cancel.
    pub(super) fn width(&self, form: OperationForm) -> Pixels {
        (if form.named { self.named } else { self.own }) + self.cancel(form)
    }

    /// The most the status takes in `form`: its label at its limit.
    pub(super) fn most(&self, form: OperationForm) -> Pixels {
        self.limit + self.cancel(form)
    }

    pub(super) fn height(&self, form: OperationForm) -> Pixels {
        if form.icon {
            self.heights.1
        } else {
            self.heights.0
        }
    }

    pub(super) fn cancel(&self, form: OperationForm) -> Pixels {
        if form.icon { self.icon } else { self.labelled }
    }

    /// The status a write with the widest label brings, in every form at
    /// the label's limit: the labels are a finite set of `&'static str`, a
    /// GitHub request's (`github_view::request_labels`) among them, which
    /// already reaches the limit at 13 and 18 pt, so none starts wider
    /// (`tests::the_status_bar_keeps_cancels_room_only_where_a_write_can_take_it`).
    pub(super) fn widest(self) -> Self {
        Self {
            own: self.limit,
            named: self.limit,
            ..self
        }
    }
}

/// The full header's labelled profile picker's width around a `label` this
/// wide, before its 230 px limit: a medium kit Button's `px_3`, the 16 px
/// icon, the label and the rem-sized caret, `gap_2` apart.
pub(super) fn profile_width(label: Pixels, window: &Window) -> Pixels {
    let rem = window.rem_size();
    let snap = |length: Pixels| window.pixel_snap(length);
    snap(rem * 0.75) * 2. + px(16.) + snap(rem * 0.5) * 2. + label + snap(rem)
}

/// The labelled Cancel's width: a small kit Button's `px_2` around the wider
/// of its labels (`authentication::CANCEL_LABELS`), so its label changing as
/// it is pressed moves nothing.
fn labelled_cancel(widths: &ChromeWidths, window: &Window) -> Pixels {
    window.pixel_snap(window.rem_size() * 0.5) * 2. + widths.cancel
}

/// How a running write's status draws: Cancel as its icon or labelled, and
/// whether the progress label names the write's repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OperationForm {
    pub(super) icon: bool,
    pub(super) named: bool,
}

impl OperationForm {
    /// The status's forms, richest first, in the responsive order (DESIGN.md,
    /// "One responsive order"): Cancel labelled beside the label naming the
    /// write's repository; then Cancel as its icon, its label leading its
    /// tooltip; then the label without its repository, which its tooltip
    /// and accessible name keep.
    pub(super) const ORDER: [Self; 3] = [
        Self {
            icon: false,
            named: true,
        },
        Self {
            icon: true,
            named: true,
        },
        Self {
            icon: true,
            named: false,
        },
    ];
}

/// Where a running write's status goes, and its form for the room it has
/// there ([`OperationStatus::form`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OperationLayout {
    pub(super) place: OperationPlace,
    pub(super) form: OperationForm,
}

/// How a Repository frame's header is arranged, worked out once per frame
/// before layout ([`GitTurtle::header_plan`]): the header, the status bar's
/// room and a running write's status all read it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct HeaderPlan {
    /// The full header's trailing controls ([`Trailing`]) and whether
    /// History's root keeps the Projects slot among them; none for the
    /// compact row.
    pub(super) full: Option<(Trailing, bool)>,
    /// Where a running write's status goes, for its label, and its form.
    pub(super) operation: OperationLayout,
    /// The width the compact row gives the status where it goes there
    /// ([`GitTurtle::compact_operation_width`]).
    pub(super) width: Option<Pixels>,
    /// The width the repository's name and path take: the full header's
    /// identity on its line ([`identity_width`]), or the most the compact
    /// row's name takes. Each line is elided in its middle to it
    /// ([`GitTurtle::shown_identity`]).
    pub(super) identity: Pixels,
    /// Whether the status bar keeps Cancel's room beside its line
    /// ([`GitTurtle::fit_status_bar`]): wherever, at the window's width and
    /// text size, a write's status could come to the bar with any header
    /// contents, the widest label's barest form ([`OperationStatus::widest`])
    /// finding no room in the header's rows; decided from the width and
    /// text size alone ([`GitTurtle::full_bar_room`], and in every compact
    /// row, whose name can take all its room), so the bar's idle hints never
    /// change form as a label changes. Elsewhere every write's status stays
    /// in the header, and the bar's hints and Details… keep that room.
    pub(super) bar_room: bool,
}

/// Which of the full header's controls that come and go a layout counts
/// ([`GitTurtle::header_layout`]): Projects or its slot among the trailing
/// controls, and History, Changes and Pull requests, which a repository
/// brings.
#[derive(Clone, Copy, Debug)]
pub(super) struct HeaderControls {
    pub(super) projects: bool,
    pub(super) repository: bool,
}

/// The full header's controls laid out in a window as `render_header` lays
/// them out ([`GitTurtle::full_header_layout`]).
pub(super) struct HeaderLayout {
    /// Each control's width and height, in order.
    pub(super) items: Vec<(Pixels, Pixels)>,
    /// Where the spacer stands among `items`, where the header keeps one.
    pub(super) spacer: Option<usize>,
    pub(super) trailing: Trailing,
    /// Where a running write's status goes, whether or not one runs.
    pub(super) operation: OperationLayout,
    /// Whether the widest label's barest form goes to the status bar with
    /// these controls and labels ([`GitTurtle::full_bar_room`]).
    pub(super) widest_to_bar: bool,
    /// How much History and Changes, where a repository brings them, and
    /// the profile can each grow before the controls' arrangement changes
    /// ([`line_slack`]): Changes in the row and in the row the trailing
    /// controls' form is decided from, the profile in the row.
    pub(super) changes_slack: Option<Pixels>,
    pub(super) profile_slack: Pixels,
    /// The room the controls wrap in, `gap` apart.
    pub(super) room: Pixels,
    pub(super) gap: Pixels,
}

/// The room the line holding item `at` leaves after its last item, as
/// [`wrapped_rows`] wraps `items` in `room`, `gap` apart: how much the item
/// can grow before that line's last item wraps. Less than nothing where the
/// item starts its line wider than the room, which no growth of it changes.
fn line_slack(items: &[(Pixels, Pixels)], at: usize, room: Pixels, gap: Pixels) -> Pixels {
    let firsts: Vec<usize> = wrapped_rows(items, room, gap)
        .into_iter()
        .map(|(first, _)| first)
        .collect();
    let start = firsts
        .iter()
        .copied()
        .filter(|&first| first <= at)
        .max()
        .unwrap_or(0);
    let end = firsts
        .iter()
        .copied()
        .find(|&first| first > at)
        .unwrap_or(items.len());
    let line = &items[start..end];
    line.iter().fold(room, |left, &(width, _)| left - width) - gap * (line.len().max(1) - 1) as f32
}

/// Whether `to_bar` holds for some width from `least` to `most` of one
/// control in the full header's wrapping row, given, for a width, whether
/// the widest status goes to the status bar and how much the control can
/// grow before the controls' arrangement changes ([`line_slack`],
/// [`HeaderLayout::changes_slack`]). Until then the controls keep
/// their lines and every room the status could take only shrinks as the
/// control grows, so each arrangement is asked where it leaves the least,
/// where its line fills exactly, which still holds the line's last control
/// ([`wrapped_rows`] breaks only past the room), and a hair short of that
/// in case rounding wrapped the control there; and the next a hair past
/// it, where the line's last control has wrapped, until `most`.
pub(super) fn to_bar_anywhere(
    least: Pixels,
    most: Pixels,
    mut to_bar: impl FnMut(Pixels) -> (bool, Pixels),
) -> bool {
    let hair = px(1. / 64.);
    let mut width = least;
    // Each step wraps a control onto a later line, so a row of a dozen
    // controls takes a few; the bound only guards against a stuck step.
    for _ in 0..32 {
        let (bar, slack) = to_bar(width);
        if bar {
            return true;
        }
        let full = width + slack;
        if slack < px(0.) || full >= most {
            return width < most && to_bar(most).0;
        }
        if slack > px(0.) && (to_bar(full).0 || (slack > hair && to_bar(full - hair).0)) {
            return true;
        }
        width = full + hair;
    }
    to_bar(most).0
}

/// The lines a wrapping flex row of `items`, each its width and height,
/// takes in `room`, `gap` apart: each line's first item and its tallest
/// item's height. Lines break as taffy breaks them, before the item that
/// takes the line's length, gaps included, past `room`.
pub(super) fn wrapped_rows(
    items: &[(Pixels, Pixels)],
    room: Pixels,
    gap: Pixels,
) -> Vec<(usize, Pixels)> {
    let mut rows: Vec<(usize, Pixels)> = Vec::new();
    let mut length = px(0.);
    for (index, &(width, item)) in items.iter().enumerate() {
        match rows.last_mut() {
            Some((_, tallest)) if length + gap + width <= room => {
                length += gap + width;
                *tallest = (*tallest).max(item);
            }
            _ => {
                rows.push((index, item));
                length = width;
            }
        }
    }
    rows
}

/// The height a wrapping flex row of `items` takes in `room`, `gap` apart on
/// both axes: its [`wrapped_rows`], each as tall as its tallest item.
fn wrapped_height(items: &[(Pixels, Pixels)], room: Pixels, gap: Pixels) -> Pixels {
    let rows = wrapped_rows(items, room, gap);
    let Some(((_, last), above)) = rows.split_last() else {
        return px(0.);
    };
    let mut height = px(0.);
    for (_, tallest) in above {
        height += *tallest + gap;
    }
    height + *last
}

/// Whether the full header drops the Projects and profile labels in this
/// window: below the scaled `COMPACT_HEADER_WIDTH` of the body it spans.
pub(super) fn narrow_header(window: &Window) -> bool {
    body_size(window).width < appearance::ui_size(COMPACT_HEADER_WIDTH)
}

/// The width the window's body is laid out at in a window `viewport` wide,
/// for this window's scale factor and decorations ([`laid_out_size`]): the
/// width the project pane's group is fitted to.
pub(super) fn body_width(viewport: Pixels, window: &Window) -> Pixels {
    let (decorations, paddings) = window_frame(window);
    laid_out_size(
        size(viewport, window.viewport_size().height),
        window.scale_factor(),
        decorations,
        paddings,
    )
    .width
}

impl GitTurtle {
    /// The chrome a Repository frame draws, decided before layout so no
    /// frame shows the other form first. The full forms' heights are
    /// predicted for this window: each control's width from the interface
    /// font at the interface size and its fixed padding, icon and gaps, the
    /// rows its header and action bar wrap to, and each row's tallest
    /// control, every length snapped to device pixels as layout snaps it.
    /// Where the window's body as it is laid out ([`body_size`]) less the
    /// tab strip, the status bar and those heights leaves History less than
    /// `history_minimum`, the chrome is compact. Notices, banners and an
    /// expanded Targets take their room from the content in either form and
    /// do not decide it, so opening Targets never changes the form of the
    /// control that opened it; a running write's status takes room from
    /// neither ([`OperationPlace`]).
    pub(crate) fn chrome(&self, window: &Window, cx: &App) -> Chrome {
        let narrow = narrow_header(window);
        if self.page != AppPage::Repository {
            return Chrome::Full { narrow };
        }
        let body = body_size(window);
        let widths = self.chrome_widths(window);
        let (header, actions) = self.full_chrome_heights(&widths, window, cx);
        let full = header + actions;
        let tabs = window.pixel_snap(repository_tabs::tab_strip_height(window, cx));
        let status = window.pixel_snap(appearance::ui_size(26.));
        let need = self
            .history_minimum(window)
            .max(self.compare_minimum(window, cx));
        if body.height - tabs - status - full >= need {
            return Chrome::Full { narrow };
        }
        // The turtle shows where the name keeps the full header's minimum
        // beside it and the compact row's other controls. Projects counts in
        // every mode, though History's root leaves it out, so the turtle,
        // the name and the toggles after it keep their places across modes.
        let rem = window.rem_size();
        let control = window.pixel_snap(appearance::ui_size(28.));
        let gap = window.pixel_snap(rem * 0.5);
        let (mut fixed, mut items) = (control * 4., 5.);
        if self.repository.is_some() {
            fixed += control * 2.
                + window.pixel_snap(rem * 0.125)
                + self.labelled_width(widths.compact_pull_requests, false, window);
            items += 2.;
        }
        let name = body.width - window.pixel_snap(rem * 0.75) * 2. - fixed - gap * (items - 1.);
        let app_icon = name - control - gap >= window.pixel_snap(appearance::ui_size(100.));
        Chrome::Compact {
            app_icon,
            name: (if app_icon { name - control - gap } else { name }).max(px(0.)),
        }
    }

    /// Which of the repository tab strip's labelled actions, Menu (on Linux)
    /// and Workspaces, keep their labels in this window: the first form in
    /// [`TabStripLabels::ORDER`] whose tab list holds every tab's whole
    /// label, to the tab's cap (`tabs_whole_width`). Content comes first
    /// (DESIGN.md, "One responsive order"), so a label gives way before any
    /// tab's name is cut, and only where the tabs need its room, one label
    /// at a time and each once as the window narrows: Workspaces' wider
    /// label first, then Menu's, so Menu, the primary control, keeps its
    /// label longest. At 18 pt in a 461 × 490 half tile Menu keeps its label
    /// beside Workspaces' icon, where both icons once left about 175 px of
    /// the list empty. The order is fixed rather than the form that labels
    /// the most room: ranked so, Menu's label went off, on and off again as
    /// the window narrowed, moving the tab list's left edge about 60 px each
    /// time. Like the chrome, it is decided before layout from the interface
    /// font ([`Self::tab_list_room`]).
    pub(crate) fn tab_strip_labels(&self, window: &Window, cx: &App) -> TabStripLabels {
        let whole = self.tabs_whole_width(window);
        // Measured once, for every form.
        let (menu, workspaces) = self.tab_strip_labelled_actions(window);
        let icons = self.tab_list_room(TabStripLabels::default(), (menu, workspaces), window, cx);
        let control = window.pixel_snap(appearance::ui_size(28.));
        let labelled = |shown: bool, width: Pixels| {
            if shown { width - control } else { px(0.) }
        };
        TabStripLabels::ORDER
            .into_iter()
            .find(|labels| {
                let room = labelled(labels.menu, menu) + labelled(labels.workspaces, workspaces);
                whole <= icons - room
            })
            .unwrap_or_default()
    }

    /// The widths Menu (none off Linux, where the menu bar holds it) and
    /// Workspaces take labelled: Menu's measured label beside its 16 px
    /// icon, and Workspaces' between its icon and its caret, in the shared
    /// `button` helper's padding and gaps.
    pub(crate) fn tab_strip_labelled_actions(&self, window: &Window) -> (Pixels, Pixels) {
        let widths = self.chrome_widths(window);
        let menu = if cfg!(target_os = "linux") {
            self.labelled_width(widths.menu, true, window)
        } else {
            px(0.)
        };
        let workspaces = self.labelled_width(widths.workspaces, true, window)
            + window.pixel_snap(appearance::ui_size(6.))
            + window.pixel_snap(window.rem_size() * 0.875);
        (menu, workspaces)
    }

    /// The room the tab strip leaves its tab list in this window, with Menu
    /// and Workspaces as `labels` has them, each labelled or its 28 px icon:
    /// the strip spans the window's body ([`body_size`]) inside its `px_2`,
    /// its controls a ring's room apart (`repository_tabs::tab_gap`), and
    /// holds the window controls
    /// (`window_chrome::strip_width`), Menu, the list, the 28 px New tab and
    /// Workspaces, every length snapped to device pixels as layout snaps
    /// it. Labels are measured as layout lays them out, rounded up to a
    /// whole pixel and then to a whole device pixel
    /// ([`laid_out_text_width`]), as the chrome's are, so the room is the
    /// room layout gives at a fractional scale factor too: the labels give
    /// way neither early nor late (rounded to whole pixels alone, at 1.5 a
    /// 71 px Menu was drawn 71⅓ px wide and a tab predicted whole was cut).
    /// Menu and Workspaces take the widths `labelled` gives them labelled
    /// ([`Self::tab_strip_labelled_actions`]), which the strip's choice
    /// measures once for every form.
    pub(crate) fn tab_list_room(
        &self,
        labels: TabStripLabels,
        (labelled_menu, labelled_workspaces): (Pixels, Pixels),
        window: &Window,
        cx: &App,
    ) -> Pixels {
        let rem = window.rem_size();
        let gap = crate::repository_tabs::tab_gap(window);
        let control = window.pixel_snap(appearance::ui_size(28.));
        let menu = if labels.menu { labelled_menu } else { control };
        let workspaces = if labels.workspaces {
            labelled_workspaces
        } else {
            control
        };
        #[cfg(target_os = "linux")]
        let (menu, decorations) = (menu + gap, crate::window_chrome::strip_width(window, cx));
        #[cfg(not(target_os = "linux"))]
        let (menu, decorations) = {
            let _ = (cx, menu);
            (px(0.), px(0.))
        };
        body_size(window).width
            - crate::repository_tabs::titlebar_left_inset(window)
            - window.pixel_snap(rem * 0.5)
            - decorations
            - menu
            - (gap + control)
            - (gap + workspaces)
    }

    /// The full header's and action bar's heights in this window: the header
    /// spans the window's body ([`body_size`]), the action bar the repository
    /// page beside the project pane.
    pub(super) fn full_chrome_heights(
        &self,
        widths: &ChromeWidths,
        window: &Window,
        cx: &App,
    ) -> (Pixels, Pixels) {
        let narrow = narrow_header(window);
        let page = self.full_actions_page(window, cx);
        (
            // A running write's status takes its room from the content and
            // never switches the form.
            self.full_header_height(
                body_size(window).width,
                narrow,
                self.back_label() != "Back to Projects",
                false,
                widths,
                window,
            ),
            self.full_actions_height(page, widths, window),
        )
    }
}

impl GitTurtle {
    /// `ChromeWidths` for the chrome's current text ([`Self::kept_chrome`]).
    pub(super) fn chrome_widths(&self, window: &Window) -> ChromeWidths {
        self.kept_chrome(window, |widths, _| *widths)
    }

    /// What `read` makes of the chrome's current widths and labels, built
    /// and measured again only when what the text is made of
    /// ([`ChromeInputs`]), the font, the sizes or the scale change, so a
    /// steady render builds none of its strings, asks the text system
    /// nothing and allocates nothing. Each window's text, and each text
    /// size, keeps its own ([`Measured`]): kept in one slot, two windows'
    /// repositories measured again on each other's frames.
    pub(super) fn kept_chrome<R>(
        &self,
        window: &Window,
        read: impl FnOnce(&ChromeWidths, &ChromeLabels) -> R,
    ) -> R {
        #[cfg(test)]
        let before = crate::test_support::allocations();
        let line = LineKey::current(window);
        let scale = window.scale_factor().to_bits();
        let inputs = self.chrome_inputs();
        let value = CHROME_WIDTHS.with_borrow_mut(|cache| {
            let (widths, labels) = cache.get_where(
                |(kept_line, kept_scale, kept)| {
                    *kept_scale == scale && *kept_line == line && *kept == inputs
                },
                || (line.clone(), scale, inputs.owned()),
                |_| {
                    let text = self.chrome_text();
                    (ChromeWidths::measure(&text, window), text.labels)
                },
            );
            read(widths, labels)
        });
        #[cfg(test)]
        CHROME_LOOKUPS.with(|counted| {
            let (lookups, allocations) = counted.get();
            let made = crate::test_support::allocations() - before;
            counted.set((lookups + 1, allocations + made));
        });
        value
    }

    /// What the chrome's text is made of now, borrowed.
    pub(super) fn chrome_inputs(&self) -> ChromeInputs<'_> {
        let names = &self.project_names;
        ChromeInputs {
            unavailable: self.shown_tab_unavailable(),
            reading: self.working_status_unread(),
            unread_branch: self.unread_branch().map(Cow::Borrowed),
            not_read: self.working_status_not_read(),
            status: self.header_status().map(|status| StatusInputs {
                entries: status.entries.len(),
                branch: status.branch.as_deref().map(Cow::Borrowed),
                head: status.head.as_deref().map(Cow::Borrowed),
                upstream: status.upstream.is_some(),
                ahead: status.ahead,
                behind: status.behind,
                operation: status.operation.as_deref().map(Cow::Borrowed),
            }),
            remotes: !self.remotes.is_empty(),
            profile: self.profile_label(),
            repository: (self.repository.as_ref()).map(|repo| NamedPath::of(repo.path(), names)),
            operation_repository: (self.operation_repository.as_deref())
                .map(|path| NamedPath::of(path, names)),
            path: (self.path.as_deref()).map(|path| NamedPath::of(path, names)),
            busy: self.operation_busy,
        }
    }

    /// The chrome's text, as [`ChromeInputs`] make it.
    pub(super) fn chrome_text(&self) -> ChromeText {
        #[cfg(test)]
        CHROME_TEXT_BUILT.with(|built| built.set(built.get() + 1));
        let status = self.header_status();
        let edge = self.repository_edge();
        // The branch picker's own word ([`crate::branch_actions`]).
        let branch = if self.shown_tab_unavailable() {
            crate::branch_actions::UNAVAILABLE.into()
        } else if let Some(branch) = status.and_then(|status| status.branch.clone()) {
            branch
        } else if self.working_status_unread() {
            (self.unread_branch()).map_or(crate::branch_actions::READING.into(), str::to_owned)
        } else if self.working_status_not_read() {
            // No status read and none being read: neither a branch nor a
            // detached HEAD, which it said after a read that failed.
            crate::branch_actions::NOT_READ.into()
        } else {
            "Detached HEAD".into()
        };
        let changes = self.changes_label();
        let (heading, heading_tooltip) = self.heading_text();
        ChromeText {
            labels: ChromeLabels {
                changes_tooltip: format!("{changes} · {}2", primary_label()).into(),
                changes: changes.into(),
                changes_badge: changes_badge_text(status.map_or(0, |status| status.entries.len())),
                heading: heading.into(),
                heading_tooltip: heading_tooltip.into(),
            },
            profile: self.profile_title(),
            // The label beside which the line is measured
            // (`compact_edge_fits`).
            compact_branch: edge
                .as_ref()
                .and_then(|edge| edge.compact_branch(false))
                .unwrap_or_else(|| branch.clone()),
            branch,
            ahead: status.map_or_else(String::new, |s| format!("{} ahead", s.ahead)),
            behind: status.map_or_else(String::new, |s| format!("{} behind", s.behind)),
            ahead_count: status.map_or_else(String::new, |s| s.ahead.to_string()),
            behind_count: status.map_or_else(String::new, |s| s.behind.to_string()),
            operation: status
                .and_then(|s| s.operation.as_ref())
                .map_or_else(String::new, |operation| format!("{operation} in progress")),
            edge: edge.as_ref().map_or_else(String::new, |edge| edge.line()),
            edge_short: edge
                .as_ref()
                .map_or_else(String::new, |edge| edge.short_line()),
            edge_action: edge
                .as_ref()
                .and_then(|edge| edge.action())
                .map_or_else(String::new, |action| action.label.to_owned()),
            edge_compact: edge
                .as_ref()
                .map_or_else(String::new, |edge| edge.compact_line()),
            name: self.repository_name(),
            busy: self.operation_busy.unwrap_or_default().to_owned(),
            busy_named: self
                .operation_busy
                .map_or_else(String::new, |label| self.operation_text(label)),
        }
    }

    /// The shared `button` helper's width around a `label` this wide: its
    /// padding, and an icon and gap before the label where it has `icon`.
    pub(super) fn labelled_width(&self, label: Pixels, icon: bool, window: &Window) -> Pixels {
        let scaled = |base: f32| window.pixel_snap(appearance::ui_size(base));
        (scaled(10.) * 2.
            + label
            + if icon {
                scaled(16.) + scaled(6.)
            } else {
                px(0.)
            })
        .max(scaled(28.))
    }

    /// Whether History's root keeps an empty slot where Projects stands in
    /// the other modes, in a full header `width` wide: wherever the slot
    /// adds no row to the header, so History lays out the controls the
    /// other modes do and the name takes the same share of the row. Where it
    /// would add a row, the other modes' row wraps and leaves the name its
    /// minimum, as History's tighter row does without the slot. On the
    /// trailing controls' own row ([`Trailing::OwnRow`]) the slot would only
    /// open that row with an empty space, so `render_header` asks only when
    /// they share a row.
    pub(super) fn keeps_projects_slot(
        &self,
        width: Pixels,
        narrow: bool,
        widths: &ChromeWidths,
        window: &Window,
    ) -> bool {
        self.full_header_height(width, narrow, true, false, widths, window)
            <= self.full_header_height(width, narrow, false, false, widths, window)
    }

    /// How a full header `width` wide, the body's as it is laid out
    /// ([`body_size`]) where it is drawn, lays out its trailing controls,
    /// decided from the other modes' controls, Projects among them, so
    /// History's root lays them out alike. A running write's status has its
    /// own place ([`OperationPlace`]), so it never changes this.
    pub(super) fn trailing(
        &self,
        width: Pixels,
        narrow: bool,
        widths: &ChromeWidths,
        window: &Window,
    ) -> Trailing {
        self.full_header_layout(width, narrow, true, false, widths, window)
            .trailing
    }

    /// How a full header `width` wide is arranged ([`HeaderPlan`]): its
    /// trailing controls ([`Self::trailing`]), whether History's root keeps
    /// the Projects slot among them ([`Self::keeps_projects_slot`], asked
    /// only where they share a row), where a running write's status goes
    /// beside the controls this mode draws ([`OperationPlace`]), for the
    /// write's label, and whether the widest label's status would go to the
    /// status bar. The controls' arrangement never depends on whether a
    /// write runs, and the status's place moves none of them, so the busy
    /// look's coming and going moves nothing.
    pub(super) fn header_arrangement(
        &self,
        width: Pixels,
        narrow: bool,
        widths: &ChromeWidths,
        window: &Window,
    ) -> HeaderPlan {
        let trailing = self.trailing(width, narrow, widths, window);
        let projects = self.back_label() != "Back to Projects";
        let slot = !projects
            && trailing == Trailing::Shared
            && self.keeps_projects_slot(width, narrow, widths, window);
        let layout =
            self.full_header_layout(width, narrow, projects || slot, false, widths, window);
        let bar_room = self.full_bar_room(width, narrow, widths, window);
        let scaled = |base: f32| window.pixel_snap(appearance::ui_size(base));
        let identity = identity_width(
            &layout.items,
            2,
            layout.spacer,
            (scaled(100.), scaled(200.)),
            layout.room,
            layout.gap,
        );
        // Every header's contents were asked, these among them.
        debug_assert!(
            bar_room || !layout.widest_to_bar,
            "the bar keeps Cancel's room wherever this header turns the widest status away"
        );
        HeaderPlan {
            full: Some((trailing, slot)),
            operation: layout.operation,
            width: None,
            identity,
            bar_room,
        }
    }

    /// Whether the status bar keeps Cancel's room beside its line in a
    /// frame whose full header is `width` wide ([`HeaderPlan::bar_room`]):
    /// wherever the widest label's barest form ([`OperationStatus::widest`])
    /// finds no room in the header's rows with some header's contents at
    /// this width and text size. Every header's contents are asked: with
    /// and without Projects or its slot, and a repository's toggles;
    /// Changes without a count or with one of up to six digits, or the
    /// longer one `widths` measures; and the profile's label from nothing to
    /// its control's 230 px limit. So the bar's idle hints change form only
    /// with the window's width or the text size, never as a branch, a
    /// count, the profile or the mode changes the header's labels, and a
    /// write whose status this header turns away finds the room kept. The
    /// widest contents alone would not do: a profile too wide for the
    /// spacer's line wraps with Settings onto a line of its own, which holds
    /// the status, where a narrower one fills that line and leaves the
    /// spacer too little, so each arrangement the contents can take is
    /// asked where it leaves the least ([`to_bar_anywhere`]). Kept for each
    /// width, text size and scale factor ([`Measured`]), since the header's
    /// insets and gaps snap to the window's device pixels; a resize asks
    /// again, and so does a window on a monitor of another scale.
    pub(super) fn full_bar_room(
        &self,
        width: Pixels,
        narrow: bool,
        widths: &ChromeWidths,
        window: &Window,
    ) -> bool {
        let line = LineKey::current(window);
        let (least, widest) = cached_width(&CHANGES_LABELS, &line, || {
            let label = |text: &str| line_widths(&[(text, appearance::ui_text(12.))], window);
            let widest = (0..10)
                .map(|digit| label(&format!("Changes · {}", digit.to_string().repeat(6))))
                .fold(px(0.), Pixels::max);
            (label("Changes"), widest)
        });
        let changes = (least.min(widths.changes), widest.max(widths.changes));
        let key = (
            line,
            window.scale_factor().to_bits(),
            f32::from(width).to_bits(),
            narrow,
            f32::from(changes.1).to_bits(),
        );
        BAR_ROOM.with_borrow_mut(|cache| {
            *cache.get(key, |_| {
                self.widest_to_bar_anywhere(width, narrow, changes, widths, window)
            })
        })
    }

    /// Whether some full header `width` wide sends the widest label's
    /// status to the bar ([`Self::full_bar_room`]): for each set of controls
    /// ([`HeaderControls`]), each arrangement Changes can take from its
    /// least to its most width (`changes`), and within it each arrangement
    /// the profile can take.
    pub(super) fn widest_to_bar_anywhere(
        &self,
        width: Pixels,
        narrow: bool,
        changes: (Pixels, Pixels),
        widths: &ChromeWidths,
        window: &Window,
    ) -> bool {
        // The profile's label grows its control up to its limit; the narrow
        // header draws its icon alone.
        let profile = if narrow {
            px(0.)
        } else {
            (window.pixel_snap(px(230.)) - profile_width(px(0.), window)).max(px(0.))
        };
        let layout = |controls: HeaderControls, changes: Pixels, profile: Pixels| {
            let widths = ChromeWidths {
                changes,
                profile,
                ..*widths
            };
            self.header_layout(width, narrow, controls, false, &widths, window)
        };
        [true, false].into_iter().any(|repository| {
            [true, false].into_iter().any(|projects| {
                let controls = HeaderControls {
                    projects,
                    repository,
                };
                let profiles = |changes: Pixels| {
                    to_bar_anywhere(px(0.), profile, |profile| {
                        let layout = layout(controls, changes, profile);
                        (layout.widest_to_bar, layout.profile_slack)
                    })
                };
                if !repository {
                    return profiles(changes.0);
                }
                to_bar_anywhere(changes.0, changes.1, |changes| {
                    let layout = layout(controls, changes, px(0.));
                    let slack = layout.changes_slack.expect("a repository's toggles");
                    (profiles(changes), slack)
                })
            })
        })
    }

    /// How the compact header draws a running write's status
    /// ([`HeaderPlan`]): before the trailing controls where the room the
    /// name's row leaves it beside the name's whole width (`name` being the
    /// most the name takes, from `Chrome::Compact`) holds the status's
    /// barest form, and the status bar elsewhere
    /// ([`OperationPlace::StatusBar`]), so the row's controls keep their
    /// place and the name stays whole. The bar keeps Cancel's room in every
    /// compact frame: a repository's name can take all of `name`, leaving
    /// the status none, so the room, decided from the window's width and
    /// text size alone ([`HeaderPlan::bar_room`]), is kept whatever the
    /// name. It once followed the name, so the bar's hints changed form as
    /// a tab with a shorter name showed.
    pub(super) fn compact_operation_place(
        &self,
        name: Pixels,
        widths: &ChromeWidths,
        window: &Window,
    ) -> HeaderPlan {
        let status = self.operation_status_size(widths, window);
        let fit = Self::compact_operation_width(status, name, widths, window);
        HeaderPlan {
            full: None,
            operation: match fit {
                Some((_, form)) => OperationLayout {
                    place: OperationPlace::Spacer,
                    form,
                },
                None => OperationLayout {
                    place: OperationPlace::StatusBar,
                    form: OperationForm::ORDER[2],
                },
            },
            width: fit.map(|(width, _)| width),
            identity: name,
            bar_room: true,
        }
    }

    /// The header's arrangement in a Repository frame drawn with `chrome`
    /// ([`Self::header_arrangement`] for the body's width,
    /// [`Self::compact_operation_place`]), for the write's label. The frame
    /// works it out once, before layout, for the header and the status bar.
    pub(super) fn header_plan(&self, chrome: Chrome, window: &Window) -> HeaderPlan {
        let widths = self.chrome_widths(window);
        match chrome {
            Chrome::Compact { name, .. } => self.compact_operation_place(name, &widths, window),
            Chrome::Full { narrow } => {
                self.header_arrangement(body_size(window).width, narrow, &widths, window)
            }
        }
    }

    /// The width `status` takes before the compact row's trailing controls,
    /// and its form, if it goes there: the room the name leaves, a gap
    /// before Projects kept, up to the form's most, where that holds the
    /// barest form. Cancel is its 28 px icon there, as every control on the
    /// row is.
    pub(super) fn compact_operation_width(
        status: OperationStatus,
        name: Pixels,
        widths: &ChromeWidths,
        window: &Window,
    ) -> Option<(Pixels, OperationForm)> {
        let gap = window.pixel_snap(window.rem_size() * 0.5);
        let room = (name - widths.name.min(name) - gap).floor();
        status
            .form(room, false)
            .map(|form| (room.min(status.most(form)), form))
    }

    /// The room a running write's status takes in the header
    /// ([`OperationStatus`]): the progress label, from its text as the write
    /// starts to its limit, and after it, `gap_2` apart, Cancel: labelled
    /// ([`labelled_cancel`]) or the shared 28 px control with its icon.
    pub(super) fn operation_status_size(
        &self,
        widths: &ChromeWidths,
        window: &Window,
    ) -> OperationStatus {
        let rem = window.rem_size();
        let snap = |length: Pixels| window.pixel_snap(length);
        let line = LineKey::line_height(window).to_pixels(appearance::ui_text(11.).into(), rem);
        let limit = snap(appearance::ui_size(OPERATION_PROGRESS_WIDTH));
        let gap = snap(rem * 0.5);
        let control = snap(appearance::ui_size(28.));
        OperationStatus {
            own: widths.busy.min(limit),
            named: widths.busy_named.min(limit),
            limit,
            labelled: gap + labelled_cancel(widths, window),
            icon: gap + control,
            heights: (snap((rem * 1.5).max(line)), snap(control.max(line))),
        }
    }

    /// The labelled Cancel's width ([`labelled_cancel`]), at which it is
    /// drawn whichever label it shows.
    pub(crate) fn labelled_cancel_width(&self, window: &Window) -> Pixels {
        labelled_cancel(&self.chrome_widths(window), window)
    }

    /// The full header's height in a window `width` wide: `render_header`'s
    /// controls in order, wrapped as layout wraps them, with Projects or its
    /// slot among the trailing controls where `projects`, and a running
    /// write's status in its place where `operation`.
    pub(super) fn full_header_height(
        &self,
        width: Pixels,
        narrow: bool,
        projects: bool,
        operation: bool,
        widths: &ChromeWidths,
        window: &Window,
    ) -> Pixels {
        let HeaderLayout {
            items, room, gap, ..
        } = self.full_header_layout(width, narrow, projects, operation, widths, window);
        let snap = |length: Pixels| window.pixel_snap(length);
        let rem = window.rem_size();
        (wrapped_height(&items, room, gap) + snap(rem * 0.375) * 2. + snap(px(1.)))
            .max(snap(appearance::ui_size(48.)))
    }

    /// `render_header`'s full-form controls in a window `width` wide
    /// ([`HeaderLayout`]): in order, each its width and height, with
    /// Projects or its slot where `projects`, and a running write's status
    /// where `operation`; how the trailing controls are laid out
    /// ([`Trailing`]), which orders them and keeps or leaves out the spacer,
    /// decided without the status; where the status goes ([`OperationPlace`]);
    /// and the room and gap they wrap in.
    pub(super) fn full_header_layout(
        &self,
        width: Pixels,
        narrow: bool,
        projects: bool,
        operation: bool,
        widths: &ChromeWidths,
        window: &Window,
    ) -> HeaderLayout {
        let controls = HeaderControls {
            projects,
            repository: self.repository.is_some(),
        };
        self.header_layout(width, narrow, controls, operation, widths, window)
    }

    /// [`Self::full_header_layout`] with the `controls` given rather than
    /// this frame's, for a header with other contents
    /// ([`Self::full_bar_room`]).
    pub(super) fn header_layout(
        &self,
        width: Pixels,
        narrow: bool,
        controls: HeaderControls,
        operation: bool,
        widths: &ChromeWidths,
        window: &Window,
    ) -> HeaderLayout {
        let HeaderControls {
            projects,
            repository,
        } = controls;
        let rem = window.rem_size();
        let snap = |length: Pixels| window.pixel_snap(length);
        let scaled = |base: f32| snap(appearance::ui_size(base));
        let line_height = LineKey::line_height(window);
        let line = |size: Pixels| snap(line_height.to_pixels(size.into(), rem));
        let control = scaled(28.);
        // The return slot keeps the labelled Projects' width in every mode.
        let back = if narrow {
            control
        } else {
            self.labelled_width(widths.projects, true, window)
        };
        let mut items = vec![
            (back, control),
            (control, control),
            // The identity takes its minimum until the row's lines are set,
            // above its path.
            (
                scaled(100.),
                line(appearance::ui_text(14.)) + snap(rem * 0.125) + line(appearance::ui_text(11.)),
            ),
        ];
        let changes_at = repository.then_some(items.len());
        if repository {
            items.push((
                snap(rem * 0.125) * 3.
                    + self.labelled_width(widths.history, false, window)
                    + self.labelled_width(widths.changes, false, window),
                control + snap(rem * 0.125) * 2.,
            ));
            items.push((
                self.labelled_width(widths.pull_requests, false, window),
                control,
            ));
        }
        let (room, gap) = (width - snap(rem * 0.75) * 2., snap(rem * 0.5));
        let (spacer, slot) = ((px(0.), px(0.)), (control, control));
        // The row Projects would take after the spacer: one the spacer or
        // Projects starts holds the trailing controls alone.
        let decided = [items.as_slice(), &[spacer, slot]].concat();
        let first = wrapped_rows(&decided, room, gap)
            .last()
            .map_or(0, |&(first, _)| first);
        let trailing = if first < items.len() {
            Trailing::Shared
        } else {
            Trailing::OwnRow {
                spacer: first > items.len(),
            }
        };
        // Within its 230 px limit, and as tall as the row's other controls.
        let profile = if narrow {
            control
        } else {
            profile_width(widths.profile, window).min(snap(px(230.)))
        };
        let spacer_at = (trailing != (Trailing::OwnRow { spacer: false })).then(|| {
            items.push(spacer);
            items.len() - 1
        });
        if projects && trailing == Trailing::Shared {
            items.push(slot);
        }
        let profile_at = items.len();
        items.push((profile, control));
        items.push((control, control));
        if projects && trailing != Trailing::Shared {
            items.push(slot);
        }
        // The status takes its richest form (`OperationForm::ORDER`) that
        // either place holds as it starts, the spacer first: in the spacer,
        // laid out empty, or after the trailing controls in the room their
        // line leaves, so it moves nothing; where neither holds even the
        // barest, the status bar draws it, which keeps Cancel's room
        // wherever any header's contents send the widest label's barest
        // there (`full_bar_room`).
        let status = self.operation_status_size(widths, window);
        let identity = (scaled(100.), scaled(200.));
        let spacer_room = spacer_at.map(|at| spacer_width(&items, at, 2, identity, room, gap));
        // After the trailing controls where their last line holds neither
        // the spacer nor the identity, which would give up the room.
        let last = wrapped_rows(&items, room, gap)
            .last()
            .map_or(0, |&(first, _)| first);
        let after = (last > 2 && spacer_at.is_none_or(|at| last > at))
            .then(|| last_line_room(&items, room, gap) - gap);
        let places = [
            (OperationPlace::Spacer, spacer_room),
            (OperationPlace::After, after),
        ];
        let place = |status: OperationStatus| {
            OperationForm::ORDER
                .into_iter()
                .find_map(|form| {
                    places
                        .iter()
                        .find(|(_, fits)| fits.is_some_and(|fits| status.width(form) <= fits))
                        .map(|&(place, _)| OperationLayout { place, form })
                })
                .unwrap_or(OperationLayout {
                    place: OperationPlace::StatusBar,
                    form: OperationForm::ORDER[2],
                })
        };
        let operation_layout = place(status);
        let widest_to_bar = place(status.widest()).place == OperationPlace::StatusBar;
        // Changes changes the arrangement where its line fills in either
        // row; where it starts its line too wide in one, it does in both.
        let changes_slack = changes_at
            .map(|at| line_slack(&decided, at, room, gap).min(line_slack(&items, at, room, gap)));
        let profile_slack = line_slack(&items, profile_at, room, gap);
        if operation && operation_layout.place == OperationPlace::After {
            let form = operation_layout.form;
            items.push((status.width(form), status.height(form)));
        }
        HeaderLayout {
            items,
            spacer: spacer_at,
            trailing,
            operation: operation_layout,
            widest_to_bar,
            changes_slack,
            profile_slack,
            room,
            gap,
        }
    }

    /// The full action bar's height, Targets collapsed, in a repository page
    /// `width` wide, with the repository edge in its barest form, which the
    /// bar keeps wherever a richer one would cost it a row (`edge_form`).
    pub(super) fn full_actions_height(
        &self,
        width: Pixels,
        widths: &ChromeWidths,
        window: &Window,
    ) -> Pixels {
        let barest = empty_state::EdgeForm::ORDER[2];
        self.full_actions_height_with(width, widths, barest, window)
    }

    /// How the full action bar draws the repository edge: the richest form
    /// (`EdgeForm::ORDER`) that costs the bar no row over the barest, as
    /// "One responsive order" makes an action an icon, then lets a caption
    /// go, before anything else gives way. Measured for the repository page
    /// as the chrome measures it. The `compact` bar, one row that never
    /// wraps, draws the barest form, and its line as its glyph where even
    /// its shortest whole form would be cut ([`Self::compact_edge_fits`]),
    /// a detached HEAD's branch picker saying that line's word instead.
    pub(crate) fn edge_form(
        &self,
        compact: bool,
        window: &Window,
        cx: &App,
    ) -> empty_state::EdgeForm {
        let [.., barest] = empty_state::EdgeForm::ORDER;
        let Some(edge) = self.repository_edge() else {
            return barest;
        };
        let widths = self.chrome_widths(window);
        if compact {
            return empty_state::EdgeForm {
                glyph: !self.compact_edge_fits(&edge, &widths, window, cx),
                ..barest
            };
        }
        let page = self.full_actions_page(window, cx);
        let least = self.full_actions_height_with(page, &widths, barest, window);
        empty_state::EdgeForm::ORDER
            .into_iter()
            .find(|form| self.full_actions_height_with(page, &widths, *form, window) <= least)
            .unwrap_or(barest)
    }

    /// Whether the compact action bar's row holds `edge`'s compact line
    /// whole beside the branch picker's whole label: the row's 28 px
    /// actions (Fetch, Pull, Push, the edge's own and Targets) keep their
    /// room, and the picker and the line share what is left, the line in
    /// its `px_2` box (`render_git_actions`). Where it would be cut, the
    /// bar draws the line's glyph, so the picker's name, the content, stays
    /// whole before a word of the line is cut.
    pub(super) fn compact_edge_fits(
        &self,
        edge: &empty_state::RepositoryEdge,
        widths: &ChromeWidths,
        window: &Window,
        cx: &App,
    ) -> bool {
        let actions = 4. + if edge.action().is_some() { 1. } else { 0. };
        window.pixel_snap(window.rem_size() * 0.5) * 2. + widths.edge_compact
            <= self.compact_line_room(actions, widths, window, cx)
    }

    /// The room the compact action bar's row leaves the line after the
    /// branch picker: the row's `actions` 28 px controls keep their room,
    /// and the picker its whole label (`render_git_actions`).
    pub(super) fn compact_line_room(
        &self,
        actions: f32,
        widths: &ChromeWidths,
        window: &Window,
        cx: &App,
    ) -> Pixels {
        let rem = window.rem_size();
        let snap = |length: Pixels| window.pixel_snap(length);
        let control = snap(appearance::ui_size(28.));
        let gap = snap(rem * 0.5);
        let room =
            self.full_actions_page(window, cx) - snap(rem * 0.75) * 2. - (control + gap) * actions;
        room - self.compact_picker(widths, window) - gap
    }

    /// The compact branch picker's width with its whole label: a medium kit
    /// Button's `px_3`, the 16 px icon and the label `gap_2` apart, and the
    /// caret after it, within its 280 px limit.
    pub(super) fn compact_picker(&self, widths: &ChromeWidths, window: &Window) -> Pixels {
        let rem = window.rem_size();
        let snap = |length: Pixels| window.pixel_snap(length);
        (snap(rem * 0.75) * 2. + px(16.) + snap(rem * 0.5) * 2. + widths.compact_branch + snap(rem))
            .min(snap(px(280.)))
    }

    /// How the Git action bar draws the ahead and behind counts. The full
    /// bar, which wraps, draws their words; the compact bar, one row, the
    /// richest form whole beside the branch picker's whole label, as "One
    /// responsive order" lets a count's words go before the count: their
    /// words, then their digits beside the arrows, then the arrows alone,
    /// the counts in the state's tooltip and accessible name. Where even the
    /// arrows would not fit, the picker gives up the room they need, its
    /// label ending in an ellipsis and whole in its tooltip and name, since
    /// the kit's Button does not shrink. At 18 pt in a 461 × 490 half tile
    /// the words were cut to "↑ 0…", and to "↑ …" beside a longer branch
    /// name.
    pub(crate) fn sync_fit(&self, compact: bool, window: &Window, cx: &App) -> SyncFit {
        let words = SyncFit {
            form: SyncForm::Words,
            picker: None,
        };
        if !compact
            || self.repository_edge().is_some()
            || self
                .header_status()
                .is_none_or(|status| status.upstream.is_none())
        {
            return words;
        }
        let widths = self.chrome_widths(window);
        let rem = window.rem_size();
        let snap = |length: Pixels| window.pixel_snap(length);
        // Fetch, Pull, Push and Targets: an edge stands in the counts' place.
        let room = self.compact_line_room(4., &widths, window, cx);
        // The state's `px_2` box and each count's 12 px arrow, the two
        // `gap_2` apart, and each count's text a `gap_1` after its arrow.
        let arrows = snap(rem * 0.5) * 2. + px(12.) * 2. + snap(rem * 0.5);
        let text = |ahead: Pixels, behind: Pixels| ahead + behind + snap(rem * 0.25) * 2.;
        if arrows + text(widths.ahead, widths.behind) <= room {
            return words;
        }
        if arrows + text(widths.ahead_count, widths.behind_count) <= room {
            return SyncFit {
                form: SyncForm::Digits,
                picker: None,
            };
        }
        SyncFit {
            form: SyncForm::Icons,
            picker: (arrows > room).then(|| {
                (self.compact_picker(&widths, window) - (arrows - room))
                    .max(snap(appearance::ui_size(28.)))
            }),
        }
    }

    /// The repository page's width beside the project pane, which the action
    /// bar spans ([`Self::repository_width`]).
    pub(super) fn full_actions_page(&self, window: &Window, cx: &App) -> Pixels {
        self.repository_width(window, cx)
    }

    /// The full action bar's height, Targets collapsed, in a repository page
    /// `width` wide: `render_git_actions`' controls in order, wrapped as
    /// layout wraps them, the repository edge in `form`.
    pub(super) fn full_actions_height_with(
        &self,
        width: Pixels,
        widths: &ChromeWidths,
        form: empty_state::EdgeForm,
        window: &Window,
    ) -> Pixels {
        let rem = window.rem_size();
        let snap = |length: Pixels| window.pixel_snap(length);
        let scaled = |base: f32| snap(appearance::ui_size(base));
        let line_height = LineKey::line_height(window);
        let line = |size: Pixels| snap(line_height.to_pixels(size.into(), rem));
        let action = scaled(34.);
        let text = line(appearance::ui_text(11.));
        // Medium kit Buttons: `px_3`, a 16 px icon and the label `gap_2`
        // apart, the branch picker's caret after it, within its 280 px limit.
        let mut items = vec![(
            (snap(rem * 0.75) * 2. + px(16.) + snap(rem * 0.5) * 2. + widths.branch + snap(rem))
                .min(snap(px(280.))),
            action,
        )];
        if let Some(status) = self.header_status() {
            let inset = snap(rem * 0.5) * 2.;
            items.push(if self.repository_edge().is_some() {
                // The edge's line and its action after it, the action below
                // the line where the row cannot hold both.
                let line = line(appearance::ui_text(12.));
                let words = if form.caption {
                    widths.edge
                } else {
                    widths.edge_short
                };
                (inset + words, line)
            } else {
                let count = px(12.) + snap(rem * 0.25);
                (
                    inset + count * 2. + widths.ahead + snap(rem * 0.5) + widths.behind,
                    text.max(px(12.)),
                )
            });
            if status.operation.is_some() {
                items.push((inset + widths.operation, snap(rem * 0.25) * 2. + text));
            }
        }
        items.push((px(0.), px(0.)));
        for label in [widths.fetch, widths.pull, widths.push] {
            items.push((
                snap(rem * 0.75) * 2. + scaled(16.) + snap(rem * 0.5) + label,
                action,
            ));
        }
        // The edge's action, after Push.
        if self
            .repository_edge()
            .is_some_and(|edge| edge.action().is_some())
        {
            items.push((
                if form.labelled {
                    self.labelled_width(widths.edge_action, true, window)
                } else {
                    scaled(28.)
                },
                scaled(28.),
            ));
        }
        items.push((
            self.labelled_width(widths.targets, true, window),
            scaled(28.),
        ));
        let rows = wrapped_height(&items, width - snap(rem * 0.75) * 2., snap(rem * 0.5));
        (rows + snap(rem * 0.25) * 2.).max(scaled(46.)) + snap(px(1.))
    }
}

/// Empties [`CHROME_WIDTHS`], the chrome's kept widths and labels, for a test
/// that counts what the chrome builds: a GPUI test's seeds share the thread
/// and its cache, so from the second seed on a text the first built is kept.
#[cfg(test)]
pub(crate) fn forget_chrome_text() {
    CHROME_WIDTHS.with_borrow_mut(|cache| *cache = Measured::new());
}

/// What the status bar's room for Cancel is kept by
/// (`GitTurtle::full_bar_room`): the font and sizes, the window's scale
/// factor, the header's width, whether it is narrow, and the widest
/// Changes. Without the scale factor a window moved to a monitor of another
/// scale, or two windows on two, read each other's answer at one logical
/// width, though the header snaps to each one's device pixels.
pub(super) type BarRoomKey = (LineKey, u32, u32, bool, u32);

thread_local! {
    /// The changes toggle's label without a count and its widest with one
    /// of six digits (`GitTurtle::full_bar_room`).
    static CHANGES_LABELS: RefCell<Option<(LineKey, (Pixels, Pixels))>> =
        const { RefCell::new(None) };
    /// Whether the status bar keeps Cancel's room, for each width and text
    /// size asked lately (`GitTurtle::full_bar_room`, [`BarRoomKey`]).
    pub(super) static BAR_ROOM: RefCell<Measured<BarRoomKey, bool>> =
        const { RefCell::new(Measured::new()) };
}

#[cfg(test)]
thread_local! {
    /// What the header's repository name and path showed in the last frame
    /// drawn (`GitTurtle::shown_identity`); the compact row shows no path.
    pub(crate) static HEADER_SHOWN: RefCell<Option<(SharedString, SharedString)>> =
        const { RefCell::new(None) };
    /// How many times the header's identity was looked up, how many of
    /// those measured it, and what the lookups allocated
    /// (`GitTurtle::shown_identity`).
    pub(super) static IDENTITY_LOOKUPS: std::cell::Cell<(usize, usize, u64)> =
        const { std::cell::Cell::new((0, 0, 0)) };
    /// How many times [`ChromeWidths`] and [`StatusWidths`] were measured,
    /// for a test.
    pub(super) static CHROME_MEASURED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The chrome's lookups (`GitTurtle::kept_chrome`), and the allocations
    /// they made, those that built its text among them, for a test.
    pub(super) static CHROME_LOOKUPS: std::cell::Cell<(usize, u64)> = const { std::cell::Cell::new((0, 0)) };
    /// How many times the labels the header draws were formatted
    /// (`GitTurtle::changes_label`, `GitTurtle::heading_text`), for a test.
    pub(super) static CHROME_LABELS_FORMATTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times the chrome's text was built (`GitTurtle::chrome_text`),
    /// for a test.
    pub(super) static CHROME_TEXT_BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
