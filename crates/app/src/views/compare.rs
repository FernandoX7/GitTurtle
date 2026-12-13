use super::*;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder;
use std::cell::RefCell;

impl GitTurtle {
    /// The inspector, its "Changed files" header laid out as `files_header`,
    /// which the window measures where it fixes the inspector's width.
    pub(crate) fn render_inspector(
        &self,
        files_header: FilesHeader,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.file_history.is_active() {
            return self.render_file_history(window, cx);
        }
        if self.revision_inspection.is_active() {
            return self.render_revision_inspector(cx);
        }
        if let Some(range) = self.history_range.as_ref() {
            return self.render_history_range_inspector(range, files_header, cx);
        }
        let colors = palette(cx);
        let Some(commit) = self
            .selected_commit
            .and_then(|index| self.commits.get(index))
        else {
            return div()
                .size_full()
                .bg(rgb(colors.panel))
                .border_l_1()
                .border_color(rgb(colors.border))
                .child(empty(
                    "Inspect a commit",
                    "Choose a commit in history to see its details and changed files.",
                ))
                .into_any_element();
        };
        let extent = self.message_extent(commit, None, window, cx);
        div()
            .debug_selector(|| "commit-inspector".into())
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(rgb(colors.panel))
            .border_l_1()
            .border_color(rgb(colors.border))
            .child(self.render_commit_message(commit, false, extent, window, cx))
            .child(
                div()
                    .id("commit-inspector-files")
                    .debug_selector(|| "commit-inspector-files".into())
                    .flex_1()
                    .min_h_0()
                    .child(self.render_files_with(files_header, cx)),
            )
            .into_any_element()
    }

    pub(super) fn render_history_range_inspector(
        &self,
        range: &HistoryRange,
        files_header: FilesHeader,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = palette(cx);
        let before_short = short_oid(&range.before_oid);
        let after_short = short_oid(&range.after_oid);
        let heading = format!("Comparing {before_short}..{after_short}");
        let heading_tip = format!("Comparing {}..{}", range.before_oid, range.after_oid);
        let subtitle = if range.swapped {
            format!(
                "{} · reversed",
                counted(range.commit_count, "commit", "commits")
            )
        } else {
            counted(range.commit_count, "commit", "commits")
        };
        let from_line = format!("From {before_short} · {}", range.before_subject);
        let to_line = format!("To {after_short} · {}", range.after_subject);
        let from_tip = format!("Before: {} — {}", range.before_oid, range.before_subject);
        let to_tip = format!("After: {} — {}", range.after_oid, range.after_subject);
        let spoken_summary = format!("{heading}. {subtitle}. {from_tip}. {to_tip}");
        let clear_tip = if self.mode == WorkspaceMode::History {
            format!("Clear commit range ({})", shortcuts::ESCAPE)
        } else {
            "Clear commit range".to_owned()
        };
        let header = native_accessibility::clips_children(
            div()
                .id("history-range-header")
                .debug_selector(|| "history-range-header".into())
                .role(Role::Group)
                .aria_label(spoken_summary)
                .flex_shrink_0()
                .min_w_0()
                .px_3()
                .py_2p5()
                .border_b_1()
                .border_color(rgb(colors.border))
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            native_accessibility::static_text(
                                div()
                                    .id("history-range-title")
                                    .debug_selector(|| "history-range-title".into()),
                                heading.clone(),
                            )
                            .min_w_0()
                            .truncate()
                            .text_size(appearance::ui_text(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(colors.text))
                            .tooltip(move |window, cx| {
                                Tooltip::new(heading_tip.clone()).build(window, cx)
                            })
                            .child(heading),
                        )
                        .child(
                            native_accessibility::static_text(
                                div()
                                    .id("history-range-count")
                                    .debug_selector(|| "history-range-count".into()),
                                subtitle.clone(),
                            )
                            .min_w_0()
                            .truncate()
                            .text_size(appearance::ui_text(11.))
                            .text_color(rgb(colors.muted))
                            .child(subtitle),
                        ),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .text_size(appearance::ui_text(11.))
                        .text_color(rgb(colors.muted))
                        .child(
                            native_accessibility::static_text(
                                div().id("history-range-from"),
                                from_tip.clone(),
                            )
                            .min_w_0()
                            .truncate()
                            .tooltip(move |window, cx| {
                                Tooltip::new(from_tip.clone()).build(window, cx)
                            })
                            .child(from_line),
                        )
                        .child(
                            native_accessibility::static_text(
                                div().id("history-range-to"),
                                to_tip.clone(),
                            )
                            .min_w_0()
                            .truncate()
                            .tooltip(move |window, cx| {
                                Tooltip::new(to_tip.clone()).build(window, cx)
                            })
                            .child(to_line),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1p5()
                        .pt_0p5()
                        .child(
                            button("history-range-swap", "Swap", "", false)
                                .debug_selector(|| "history-range-swap".into())
                                .accessibility_label("Swap comparison direction")
                                .tooltip("Swap before and after revisions")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.swap_history_range(window, cx);
                                })),
                        )
                        .child(
                            button("history-range-clear", "Clear", "", false)
                                .debug_selector(|| "history-range-clear".into())
                                .accessibility_label("Clear commit range")
                                .tooltip(clear_tip)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.clear_history_range(window, cx);
                                })),
                        ),
                ),
        );
        div()
            .debug_selector(|| "history-range-inspector".into())
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(rgb(colors.panel))
            .border_l_1()
            .border_color(rgb(colors.border))
            .child(header)
            .child(
                div()
                    .id("commit-inspector-files")
                    .debug_selector(|| "commit-inspector-files".into())
                    .flex_1()
                    .min_h_0()
                    .child(self.render_files_with(files_header, cx)),
            )
            .into_any_element()
    }

    /// The author and the date and hash lines are selectable after the
    /// message in `selection`'s document; parents stay controls. The commit's
    /// Actions stands in the message toolbar, outside this scrolling area.
    /// Each parent's control reads "P1 · ‹hash›" where the widest such label
    /// fits the inspector, and otherwise only "P1", its tooltip and
    /// accessible name keeping the full hash: the 148 px "P1 · ‹hash›" in the
    /// 128.5 px of an 18 pt half tile's inspector widened the metadata past
    /// it, and the date line wrapped at that width ran past the edge.
    pub(crate) fn render_commit_metadata(
        &self,
        commit: &Commit,
        selection: &commit_message::Selection,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = palette(cx);
        let labels = commit
            .parents
            .iter()
            .take(128)
            .enumerate()
            .map(|(i, parent)| format!("P{} · {}", i + 1, short_oid(parent)))
            .collect::<Vec<_>>();
        let hashes = self
            .inspector_message
            .details_room()
            .is_none_or(|room| parent_controls_width(&labels, window) <= room);
        // The list paints the metadata's whole row once its top is in view,
        // so Tab reaches a parent's control below the message's fold, where
        // the frame cuts it away: revealed whole with its ring's room as the
        // keyboard moves onto it, by the message's reveal
        // (`commit_message::State::parent_reveal`). Below what the list
        // draws at all, Tab meets a stand-in in the control's place, and the
        // control it brings in asks the list to show it as it prepaints
        // (`commit_message::ParentStops`).
        let reveal = self.inspector_message.parent_reveal();
        let stops = self.inspector_message.parent_stops();
        let room = appearance::button_ring_room(cx);
        let mut parents = div().flex().flex_wrap().gap_1();
        for (i, (parent, label)) in commit.parents.iter().zip(labels).enumerate() {
            let name = format!("Compare against parent {} · {}", i + 1, parent);
            let control = if hashes {
                button(("parent", i), label, "", self.parent == i).accessibility_label(name.clone())
            } else {
                let control = button(("parent", i), format!("P{}", i + 1), "", self.parent == i);
                if i == 0 {
                    compact_control_label(control, "commit-parent-0", name.clone())
                } else {
                    control.accessibility_label(name.clone())
                }
            };
            let focus = self.inspector_message.parent_focus(i, cx);
            let control = control
                .track_focus(&focus)
                .debug_selector(move || format!("commit-parent-{i}"))
                .tooltip(name)
                .on_click(
                    cx.listener(move |this, _, window, cx| this.change_parent(i, window, cx)),
                );
            parents = parents.child(match (&reveal, &stops) {
                (Some(reveal), Some(stops)) => {
                    let report = reveal.control(focus.clone(), room);
                    let stops = stops.clone();
                    gpui_kit::base::ElementExt::on_prepaint(control, move |bounds, window, cx| {
                        report(vec![bounds], window, cx);
                        stops.prepainted(&focus, bounds, room, window);
                    })
                    .into_any_element()
                }
                _ => control.into_any_element(),
            });
        }
        if commit.parents.len() > 128 {
            parents = parents.child(format!("Showing 128 of {} parents", commit.parents.len()));
        }
        if commit.parents.is_empty() {
            parents = parents.child("Root commit · empty-tree comparison");
        }
        let name: SharedString = commit_message::summary(&commit.author).into();
        let [author, date] = selection.metadata([
            name.clone(),
            format!(
                "{} · {}",
                full_date(commit.timestamp),
                short_oid(&commit.oid)
            )
            .into(),
        ]);
        // The message's document is read as a whole and clips nothing, and
        // AccessKit compares a control with its nearest clipping parent
        // alone, so this group clips its controls: the parents below the
        // part of the details the window draws leave the tree. It ends at
        // its last row, so details that fit draw no scrollbar: its bottom
        // padding alone scrolled 13 px at 18 pt in a 1,000 × 680 window.
        native_accessibility::clips_children(
            div()
                .id("commit-metadata")
                .debug_selector(|| "commit-metadata".into())
                .role(Role::Group)
                .aria_label("Commit author and comparison parents")
                // The list's width, as the message's pieces take: sized by
                // its content, the group could lay out wider than the
                // inspector, whose edge then cut its lines.
                .w_full()
                .min_w_0()
                .px_3()
                .pt_3()
                .flex()
                .flex_col()
                .gap_2()
                .text_size(appearance::ui_text(11.))
                .text_color(rgb(colors.muted))
                .child(author_line(name, author))
                // The commit's identifier ends the date's line, which an
                // element of its own holds, so a test reads the face the
                // identifier takes where it is drawn.
                .child(
                    div()
                        .child(date)
                        .children(font_probe("inspector-identifier")),
                )
                .child(parents)
                .children(
                    self.commit_signature
                        .as_ref()
                        .filter(|(oid, _)| oid == &commit.oid)
                        .map(|(_, sig)| {
                            let (badge_label, raw_color) = match sig.trust {
                                gitturtle_core::SignatureTrust::Good => {
                                    (format!("Verified {}", sig.format.label()), colors.accent)
                                }
                                gitturtle_core::SignatureTrust::GoodUntrusted
                                | gitturtle_core::SignatureTrust::ExpiredSignature
                                | gitturtle_core::SignatureTrust::ExpiredKey
                                | gitturtle_core::SignatureTrust::MissingKey
                                | gitturtle_core::SignatureTrust::Unverified => (
                                    format!("Signed ({} · unverified)", sig.format.label()),
                                    colors.warning,
                                ),
                                gitturtle_core::SignatureTrust::Bad
                                | gitturtle_core::SignatureTrust::RevokedKey => (
                                    format!("Invalid {} signature", sig.format.label()),
                                    colors.removed,
                                ),
                            };
                            let color = colors.small_label(raw_color, &[colors.panel]);
                            let mut tip_parts = vec![badge_label.clone()];
                            if let Some(signer) = &sig.signer {
                                tip_parts.push(format!("Signer: {signer}"));
                            }
                            if let Some(key) = &sig.key_id {
                                tip_parts.push(format!("Key: {key}"));
                            }
                            tip_parts.push(sig.detail.clone());
                            let tip = tip_parts.join("\n");
                            let spoken = tip_parts.join(". ");
                            native_accessibility::static_text(
                                div()
                                    .id("commit-signature-badge")
                                    .debug_selector(|| "commit-signature-badge".into()),
                                spoken,
                            )
                            .self_start()
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(7.))
                            .border_1()
                            .border_color(rgb(color))
                            .text_size(appearance::ui_text(10.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(color))
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                    .build(window, cx)
                            })
                            .child(badge_label)
                        }),
                ),
        )
        .into_any_element()
    }

    pub(crate) fn render_files(&self, cx: &mut Context<Self>) -> AnyElement {
        self.render_files_with(FilesHeader::WHOLE, cx)
    }

    /// The changed files, their header laid out as `header`.
    pub(super) fn render_files_with(
        &self,
        header: FilesHeader,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = palette(cx);
        let visible = self.filtered_file_indices(cx);
        // A filter that matches nothing offers Clear beside it, where the
        // list below, as short as 74 px at 18 pt in a half tile, has room
        // only for its line.
        let no_match = visible.is_empty()
            && !self.file_paths.pending
            && self.file_paths.error.is_none()
            && self.loading.is_none()
            && !self.file_filter.read(cx).value().is_empty();
        let clear = no_match.then(|| {
            empty_state::action("files-clear-filter", "", "close")
                .accessibility_label("Clear path filter")
                .tooltip("Clear path filter")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.file_filter
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    this.change_file_filter(window, cx);
                    window.focus(&this.file_focus, cx);
                }))
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(rgb(colors.border))
            .child(
                // The count never shrinks: in an inspector the window pins
                // too narrow for the whole label beside it, the label leaves,
                // its words staying in the count's tooltip and accessible
                // name, then the count. The label's truncation only guards a
                // measurement a fraction of a pixel short.
                div()
                    .debug_selector(|| "changed-files-header".into())
                    .h(crate::appearance::ui_size(36.))
                    .flex_shrink_0()
                    .min_w_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .text_size(crate::appearance::ui_text(11.))
                    .text_color(rgb(colors.muted))
                    .font_weight(FontWeight::MEDIUM)
                    .gap_2()
                    .child(icon("changes", 15., colors.muted))
                    .when(header.label, |row| {
                        row.child(
                            div()
                                .debug_selector(|| "changed-files-label".into())
                                .min_w_0()
                                .truncate()
                                .child(FILES_LABEL_TEXT),
                        )
                    })
                    .when(header.count, |row| {
                        let count = self.files.len();
                        row.child(
                            div()
                                .id("changed-files-count")
                                .debug_selector(|| "changed-files-count".into())
                                // Without its label the count says what it
                                // counts.
                                .when(!header.label, |chip| {
                                    let name: SharedString =
                                        format!("{FILES_LABEL_TEXT} · {count}").into();
                                    note_compact_label("changed-files-count", &name);
                                    // AccessKit adapters read a label's text
                                    // from its value.
                                    chip.role(Role::Label)
                                        .aria_label(name.clone())
                                        .aria_value(name.clone())
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(name.clone()).build(window, cx)
                                        })
                                })
                                .flex_shrink_0()
                                .px_1p5()
                                .py_0p5()
                                .rounded(px(4.))
                                .bg(rgb(colors.hover))
                                .text_size(crate::appearance::ui_text(10.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(crate::appearance::labels(cx).count))
                                .child(self.files.len().to_string()),
                        )
                    }),
            )
            .child(
                div()
                    .relative()
                    .px_3()
                    .pb_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.file_filter)
                                .aria_label(CHANGED_FILTER_NAME)
                                .text_size(appearance::ui_text(12.)),
                        ),
                    )
                    .children(clear)
                    // Painted after the field, it fits its placeholder.
                    .child(crate::workspace::placeholder_fit(
                        self.file_filter.clone(),
                        &CHANGED_FILTER_FIT,
                        &[
                            CHANGED_FILTER_PLACEHOLDER,
                            crate::workspace::FILTER_SHORT_PLACEHOLDER,
                        ],
                        12.,
                    )),
            )
            .child(native_accessibility::clips_children(
                div()
                    .id("files-pane")
                    .debug_selector(|| "files-pane".into())
                    .role(Role::ListBox)
                    .aria_label("Changed files")
                    .tab_stop(true)
                    .key_context("GitTurtleList")
                    .track_focus(&self.file_focus)
                    .on_action(cx.listener(
                        |this, _: &gpui_kit::component::input::Copy, window, cx| {
                            this.copy_list_item(ListCopy::FilePath, window, cx)
                        },
                    ))
                    .on_action(cx.listener(
                        |this, _: &native_accessibility::RowActions, window, cx| {
                            this.open_changed_file_menu(window, cx)
                        },
                    ))
                    .border_1()
                    .border_color(rgb(colors.border))
                    .when(self.focus_ring.shows(&self.file_focus), |pane| {
                        pane.border_color(rgb(colors.accent))
                    })
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.pane = Pane::Files;
                            window.focus(&this.file_focus, cx);
                        }),
                    )
                    // Before the list, which applies its reveal in the same
                    // frame ([`Self::list_viewport_probe`]).
                    .child(self.list_viewport_probe(false, cx))
                    .child(if visible.is_empty() && self.file_paths.pending {
                        empty(
                            "Filtering changed paths…",
                            "Matching the current file snapshot.",
                        )
                    } else if visible.is_empty()
                        && let Some(error) = &self.file_paths.error
                    {
                        empty("Path filter unavailable", error)
                    } else if visible.is_empty()
                        && let Some(loading) = self.loading
                    {
                        empty(loading, "")
                    } else if visible.is_empty()
                        && let Some(error) = &self.error
                        && self.history_range.is_some()
                    {
                        empty("Could not compare commits", error)
                    } else if visible.is_empty() && self.file_filter.read(cx).value().is_empty() {
                        EmptyState::new(
                            "files-empty",
                            if self.history_range.is_some() {
                                "No file changes in this commit range"
                            } else {
                                "No file changes against this parent"
                            },
                        )
                        .pane(cx)
                    } else if visible.is_empty() {
                        // Clear sits beside the filter, above.
                        EmptyState::new("files-no-match", "No matches").pane(cx)
                    } else {
                        uniform_list(
                            "files",
                            visible.len(),
                            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                                let visible = this.filtered_file_indices(cx);
                                range
                                    .filter_map(|i| visible.get(i).copied())
                                    .map(|i| this.render_file_row(i, header.status, cx))
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .size_full()
                        .track_scroll(&self.file_scroll)
                        .into_any_element()
                    })
                    .children(self.file_menu.as_ref().map(|menu| {
                        menu.render("changed-file-menu-overlay", Self::dismiss_file_menu, cx)
                    })),
            ))
            .into_any_element()
    }

    /// Opens the selected commit's menu beside its row, from Shift-F10 or the
    /// Menu key: the menu a right-click on the row opens. It ends at the
    /// list's trailing inset in the part of the list the viewport shows,
    /// where the columns scroll sideways, so it leaves the graph's lanes in
    /// view. It belongs to its commit, not to the row's place: where a
    /// quiet reload brings commits above it, it stays open beside the row
    /// that holds its commit now, and it closes only once no row does.
    pub(super) fn open_commit_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.commit_menu.is_some() || window.has_active_dialog(cx) || window.has_active_sheet(cx)
        {
            return;
        }
        let Some(index) = self.selected_commit else {
            return;
        };
        let Some(row) = self.visible.iter().position(|visible| *visible == index) else {
            return;
        };
        let Some(commit) = self.commits.get(index) else {
            return;
        };
        let oid = commit.oid.clone();
        let commit = recovery::commit_target(commit);
        let inset = appearance::ui_size(appearance::PANE_INSET);
        // The list's right edge in the part the viewport shows, inside the
        // 1 px edge drawn there (`history_list_edge`).
        let list = self.history_scroll.0.borrow().base_handle.bounds().right();
        let shown = self.history_horizontal.bounds().right() - px(1.);
        // Its row lies inside that edge, over the list's 1 px padding: a
        // row whose foot lies under it opens its menu without moving the
        // list.
        let anchor = native_accessibility::ListRow::new(
            &self.history_scroll,
            row,
            window.pixel_snap(px(self.settings.density.history_row_height())),
            inset,
        )
        .trailing(list.min(shown) - inset)
        .framed(px(1.));
        let place = anchor.place();
        let (owner, repository) = (cx.entity().downgrade(), self.path.clone());
        // A row still holds the commit, and the menu is drawn beside it: an
        // Undo or an Amend takes the commit from History as the write's
        // quiet reload lands, and commits arriving above it move its row
        // down. The row it was last beside is asked first, so a check while
        // nothing moved reads one row.
        let shown = repository.clone();
        // The selected commit a reload took away stays listed, retained at
        // the list's end for its inspector, but no longer in History: its
        // menu goes, as one opened on HEAD before an Undo must, which
        // offered a Revert of the commit the Undo had taken away.
        let holds = move |app: &GitTurtle| {
            let holds = |row: usize| {
                app.visible
                    .get(row)
                    .filter(|index| app.automatic.retained_commit != Some(**index))
                    .and_then(|index| app.commits.get(*index))
                    .is_some_and(|commit| commit.oid == oid)
            };
            let row = Some(place.get())
                .filter(|row| holds(*row))
                .or_else(|| (0..app.visible.len()).find(|row| holds(*row)));
            if let Some(row) = row {
                place.set(row);
            }
            app.path == shown && row.is_some()
        };
        let head_of = commit.clone();
        let build = Self::keyboard_commit_menu(owner, repository, commit);
        self.commit_menu = Some(
            native_accessibility::KeyboardMenu::following(
                anchor,
                self.focus.clone(),
                build,
                holds,
                // Built again as the commit becomes or stops being HEAD,
                // which adds or takes away Amend and Undo.
                Some(head_of),
                Self::dismiss_commit_menu,
                self,
                window,
                cx,
            )
            .refuses_while_paused(Self::refuse_commit_menu_while_paused),
        );
        cx.notify();
    }

    /// Closes the commit list's keyboard menu. A press outside it leaves
    /// focus in the menu, so focus returns to the list; an item or Escape
    /// has moved it already, to the list or to the dialog the item opened.
    pub(super) fn dismiss_commit_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.commit_menu.take() {
            if menu.has_focus(window, cx) || window.focused(cx).is_none() {
                window.focus(&self.focus, cx);
            }
            cx.notify();
        }
    }

    /// Opens the highlighted changed file's menu beside its row, from
    /// Shift-F10 or the Menu key: the menu a right-click on the row opens.
    /// It belongs to its file, by path, not to the row's place: where the
    /// rows change under it, as a slow path filter's answer or the commit's
    /// files landing again replace them, it stays open beside the row that
    /// holds its file now, and it closes, focus back on the list, only once
    /// no row does or another commit's files are shown.
    pub(super) fn open_changed_file_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_menu.is_some() || window.has_active_dialog(cx) || window.has_active_sheet(cx) {
            return;
        }
        let Some(index) = self.selected_file else {
            return;
        };
        let Some(row) = self
            .filtered_file_indices(cx)
            .iter()
            .position(|visible| *visible == index)
        else {
            return;
        };
        let Some(file) = self.files.get(index).cloned() else {
            return;
        };
        let commit = self.changed_file_revision(&file);
        let range_pair = self
            .history_range
            .as_ref()
            .map(|range| (range.before_oid.clone(), range.after_oid.clone()));
        let anchor = native_accessibility::ListRow::new(
            &self.file_scroll,
            row,
            window.pixel_snap(px(self.settings.density.file_row_height())),
            appearance::ui_size(appearance::PANE_INSET),
        )
        // Inside the pane's 1 px border, as the commit list is in its edge.
        .framed(px(1.));
        let place = anchor.place();
        let (owner, repository) = (cx.entity().downgrade(), self.path.clone());
        let (shown, of) = (repository.clone(), commit.clone());
        // The entry by both its paths, so two entries sharing one path, as a
        // rename's source and a file added in its place, stay apart.
        let entry = (file.old_path.clone(), file.new_path.clone());
        let menu_file = file.clone();
        // A row still holds the file, and the menu is drawn beside it. The
        // row it was last beside is asked first, so a check while nothing
        // moved reads one row; the rows are the list's own, read again only
        // where they changed.
        let holds = move |app: &GitTurtle| {
            let current_range = app
                .history_range
                .as_ref()
                .map(|range| (range.before_oid.as_str(), range.after_oid.as_str()));
            let expected_range = range_pair
                .as_ref()
                .map(|(before, after)| (before.as_str(), after.as_str()));
            if app.path != shown
                || app.changed_file_revision(&menu_file) != of
                || current_range != expected_range
            {
                return false;
            }
            let is_entry = |file: &FileChange| file.old_path == entry.0 && file.new_path == entry.1;
            // While the filter's answer for the files as they now stand is
            // pending, as the commit's files landing again under a query
            // leave it, no row is known yet: the menu stays while the files
            // hold its entry, its place kept until the rows are known.
            let Some(rows) = app.answered_file_rows() else {
                return app.files.iter().any(&is_entry);
            };
            let holds = |row: usize| {
                rows.get(row)
                    .and_then(|index| app.files.get(*index))
                    .is_some_and(is_entry)
            };
            let row = Some(place.get())
                .filter(|row| holds(*row))
                .or_else(|| (0..rows.len()).find(|row| holds(*row)));
            if let Some(row) = row {
                place.set(row);
            }
            row.is_some()
        };
        let paused = self.integration_state.is_some();
        let wait = self.menu_wait();
        self.file_menu = Some(native_accessibility::KeyboardMenu::open_while(
            anchor,
            self.file_focus.clone(),
            move |menu, window, cx| {
                changed_file_menu(
                    menu, owner, repository, file, commit, paused, wait, window, cx,
                )
            },
            holds,
            Self::dismiss_file_menu,
            window,
            cx,
        ));
        cx.notify();
    }

    /// The text the comparison's pane shows this frame, whose keyboard focus
    /// draws a ring on its edge (`FocusRing::edge`): the editor of the patch,
    /// the Before or the After text, which the pane rings, or Split, whose
    /// sides ring their own. `None` where the pane shows anything else, as
    /// an error ("Preview unavailable"), an empty patch, Blame, a document or
    /// an image, though an editor kept from before may still hold focus. The
    /// preview's ring and the inspector's row marker both ask it, so the row
    /// gives up its accent only where the ring is drawn.
    pub(crate) fn shown_text(&self) -> Option<ShownText<'_>> {
        if !self.shows_selected_file() {
            return None;
        }
        let Some(Content::Text { patch, .. }) = self.content.as_deref() else {
            return None;
        };
        match self.text_mode {
            TextMode::Split => self.split_view.as_ref().map(ShownText::Split),
            TextMode::Unified if patch.is_empty() => None,
            TextMode::Unified => self.patch_editor.as_ref().map(ShownText::Editor),
            TextMode::Before => self.before_editor.as_ref().map(ShownText::Editor),
            TextMode::After => self.after_editor.as_ref().map(ShownText::Editor),
            TextMode::Formatted => self.formatted_editor.as_ref().map(ShownText::Editor),
            TextMode::Diagrams | TextMode::Markdown | TextMode::Table => None,
        }
    }

    /// Whether the comparison's pane shows the selected file's content: out
    /// of History, with a file selected, and no error or Blame in its place.
    pub(super) fn shows_selected_file(&self) -> bool {
        self.mode != WorkspaceMode::History
            && !self.blame.is_visible()
            && self.error.is_none()
            && self
                .selected_file
                .and_then(|index| self.files.get(index))
                .is_some()
    }

    /// Whether the comparison's text draws the keyboard ring on its pane's
    /// edge this frame ([`Self::shown_text`]), in Compare or a Working
    /// preview, or Blame's lines or the rendered Markdown, which ring their
    /// own, stand in its place. The inspector's selected row, whose leading
    /// marker stands a few pixels right of that edge, then leaves the accent
    /// to the ring.
    pub(crate) fn text_ring_shows(&self, cx: &App) -> bool {
        // Blame's lines, shown over the comparison, ring their own edge.
        if self.blame.is_visible() {
            return self.blame.ring_shows(&self.focus_ring);
        }
        let shows =
            |editor: &Entity<EditorState>| self.focus_ring.shows(&editor.read(cx).focus_handle(cx));
        match self.shown_text() {
            Some(ShownText::Editor(editor)) => shows(editor),
            Some(ShownText::Split(view)) => view.read(cx).editors().iter().any(shows),
            // The rendered Markdown, the selected file's, rings its own
            // edge.
            None => {
                self.text_mode == TextMode::Markdown
                    && self.shows_selected_file()
                    && self
                        .markdown_view
                        .as_ref()
                        .is_some_and(|view| view.read(cx).ring_shows())
            }
        }
    }

    /// The leading marker of the inspector's selected row: the accent, except
    /// while the comparison's text beside it shows its keyboard ring
    /// ([`Self::text_ring_shows`]), where the ring is the one accent stroke
    /// and the row's selected fill keeps the selection in view; at 13 pt in a
    /// 461 px window the two read as one doubled stroke. Transparent, the
    /// marker shows the row's own fill, hovered or not, and nothing moves.
    pub(crate) fn selected_row_marker(&self, cx: &App) -> Rgba {
        if self.text_ring_shows(cx) {
            rgba(0)
        } else {
            rgb(palette(cx).accent)
        }
    }

    /// A changed file's row. `status` shows its status word beside the name;
    /// without it, in an inspector too narrow for both (`FilesHeader`), the
    /// status tile's icon and colour carry the status and the name takes the
    /// width, the word staying in the row's accessible name.
    pub(crate) fn render_file_row(
        &self,
        index: usize,
        status: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = palette(cx);
        let file = &self.files[index];
        let active = self.selected_file == Some(index);
        let path = file.path();
        let full_path = path.display().to_string();
        let history_owner = cx.entity().downgrade();
        let history_repository = self.path.clone();
        let history_file = file.clone();
        let history_commit = self.changed_file_revision(file);
        let (symbol, color, label) = match file.status.letter() {
            "A" => ("file-added", colors.added, "New"),
            "D" => ("file-deleted", colors.removed, "Deleted"),
            "R" => ("file-renamed", colors.renamed, "Renamed"),
            "T" => ("file-type", colors.modified, "Type"),
            _ => ("file-modified", colors.modified, "Modified"),
        };
        let row = div()
            .id(changed_file_id(file))
            .debug_selector(move || {
                if active {
                    "selected-changed-file".into()
                } else {
                    format!("changed-file-{index}")
                }
            })
            .role(Role::ListBoxOption)
            .aria_label(format!("{} · {}", path.display(), file.status.label()))
            .aria_selected(active)
            .when(active, |row| row.aria_active_descendant())
            .tooltip(move |window, cx| Tooltip::new(full_path.clone()).build(window, cx))
            .w_full()
            .h(px(self.settings.density.file_row_height()))
            .flex()
            .items_center()
            .gap_2()
            // Its tile stands at the inspector's edge, where the header's
            // icon and the toolbar's frames do: the list's 1 px edge and the
            // row's 2 px marker come out of the pane's inset (DESIGN.md, "One
            // left edge"). It stood 3 px past them.
            .pl(crate::appearance::ui_size(crate::appearance::PANE_INSET) - px(3.))
            .pr_3()
            .bg(rgb(if active {
                colors.selected
            } else {
                colors.panel
            }))
            .border_l_2()
            .border_color(if active {
                self.selected_row_marker(cx)
            } else {
                rgb(colors.panel)
            })
            .hover(|s| s.bg(rgb(colors.row_hover(active))))
            .active(|s| s.bg(rgb(colors.selected)))
            .cursor_pointer()
            .child(
                div()
                    .size(px(26.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .bg(rgba((color << 8) | 0x18))
                    .child(icon(symbol, 16., color)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    // Each line fits whole or ends in an ellipsis inside the
                    // row, never cut by its side, as a Working row's do.
                    .child(
                        ellipsis_end(
                            div().debug_selector(move || format!("changed-file-name-{index}")),
                        )
                        .text_size(crate::appearance::ui_text(12.))
                        .child(
                            path.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned(),
                        ),
                    )
                    .child(
                        ellipsis_end(
                            div().debug_selector(move || format!("changed-file-directory-{index}")),
                        )
                        .text_size(crate::appearance::ui_text(10.))
                        .text_color(rgb(colors.muted))
                        .child(
                            path.parent()
                                .filter(|p| !p.as_os_str().is_empty())
                                .map(|p| p.to_string_lossy().into_owned())
                                .unwrap_or("Repository root".into()),
                        ),
                    ),
            )
            .when(status, |row| {
                row.child(
                    div()
                        .debug_selector(|| "changed-file-status".into())
                        .flex_shrink_0()
                        .px_1()
                        .py_0p5()
                        .rounded(px(3.))
                        .text_size(crate::appearance::ui_text(10.))
                        .text_color(rgb(colors.text))
                        .child(label),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| this.select_file(index, window, cx)));
        // The list draws part of the row its foot cuts, and AT-SPI reported
        // that row whole past the list and the window's foot; its node
        // reports the part of it the list draws, as History's rows do.
        native_accessibility::clips_children(row)
            .app_context_menu(move |menu, window, cx| {
                let (paused, wait) = history_owner.upgrade().map_or((false, None), |owner| {
                    let owner = owner.read(cx);
                    (owner.integration_state.is_some(), owner.menu_wait())
                });
                changed_file_menu(
                    menu,
                    history_owner.clone(),
                    history_repository.clone(),
                    history_file.clone(),
                    history_commit.clone(),
                    paused,
                    wait,
                    window,
                    cx,
                )
            })
            .follows_writes(cx.entity().downgrade())
            .into_any_element()
    }
    /// `column_min` is the preview column's narrowest width; the path row keeps
    /// 220 px before the modes wrap below it, but never more than that column
    /// holds, and its buttons wrap below the path rather than clip.
    ///
    /// The preview is laid out for the column's width in the frame it is
    /// drawn ([`crate::in_frame`]): its toolbar's groups (the path's actions,
    /// the text modes, or an image's modes and zooms), the review options,
    /// the footer's whole or short line and what gives way beneath an image
    /// are chosen from that width, so a width change never draws a frame
    /// with the choice of the frame before.
    pub(crate) fn render_preview(&self, column_min: Pixels, cx: &mut Context<Self>) -> AnyElement {
        if self.blame.is_visible() {
            // Laid out for the pane's size in the frame it is drawn, as the
            // preview below is: what Blame's header shows is chosen from it,
            // and a dragged inspector moves it, not the window.
            let owner = cx.entity().downgrade();
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    crate::in_frame::in_frame(move |bounds, window, cx| {
                        owner
                            .update(cx, |this, cx| this.render_blame(bounds.size, window, cx))
                            .unwrap_or_else(|_| div().into_any_element())
                    })
                    .named("blame"),
                )
                .into_any_element();
        }
        let owner = cx.entity().downgrade();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                crate::in_frame::in_frame(move |bounds, window, cx| {
                    owner
                        .update(cx, |this, cx| {
                            this.render_preview_at(column_min, bounds.size.width, window, cx)
                        })
                        .unwrap_or_else(|_| div().into_any_element())
                })
                .named("compare-preview"),
            )
            .into_any_element()
    }

    /// The preview [`Self::render_preview`] draws, in a column `column` wide.
    pub(super) fn render_preview_at(
        &self,
        column_min: Pixels,
        column: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = palette(cx);
        let quick_source = self.is_quick_source();
        // A marked tab's Changes shows nothing from before: a working file
        // previewed before the mark is the last status's, so the column
        // draws no path, actions, modes or footer for it and says the mark
        // (below). It kept that file's preview and toolbar beside the
        // list's "Changes unavailable".
        let marked_working = self.mode == WorkspaceMode::Working && self.shown_tab_unavailable();
        let file = (self.selected_file)
            .and_then(|index| self.files.get(index))
            .filter(|_| !marked_working);
        let path = file
            .map(|file| file.path().to_string_lossy().into_owned())
            .unwrap_or("File comparison".into());
        let copy_path = path.clone();
        let history_index = self
            .selected_file
            .filter(|_| self.mode != WorkspaceMode::Working && !self.file_history.is_active());
        let text = !marked_working && matches!(self.content.as_deref(), Some(Content::Text { .. }));
        let blame_index = if self.mode == WorkspaceMode::Working {
            self.working_selected.map(|(index, _)| index)
        } else {
            self.selected_file
        }
        .filter(|_| text);
        // The path keeps its room before its actions keep theirs: Blame
        // gives up its label, then the actions fold into one menu.
        let row = file.map_or(PathRow::WHOLE, |file| {
            self.path_actions(
                &file.path().display().to_string(),
                history_index.is_some(),
                blame_index.is_some(),
                text,
                (column, column_min),
                window,
            )
        });
        // The toolbar's `px_3` is 1.5 rem on both sides.
        let path_room = (column_min - appearance::ui_size(19.5)).max(px(0.));
        let mut path_controls = div()
            .min_h(appearance::ui_size(28.))
            .min_w(appearance::ui_size(220.).min(path_room))
            .flex_1()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .children(
                self.working_selected
                    .filter(|_| self.mode == WorkspaceMode::Working && !marked_working)
                    .map(|(_, area)| {
                        let staged = area == gitturtle_core::ChangeArea::Staged;
                        let labels = crate::appearance::labels(cx);
                        div()
                            .debug_selector(|| "preview-change-area".into())
                            .flex_shrink_0()
                            .px_2()
                            .py_1()
                            .rounded(px(4.))
                            .text_size(crate::appearance::ui_text(10.))
                            .text_color(rgb(if staged {
                                labels.added
                            } else {
                                labels.unstaged
                            }))
                            .bg(rgb(if staged {
                                colors.added_background
                            } else {
                                colors.subtle
                            }))
                            .child(if staged { "Staged" } else { "Unstaged" })
                    }),
            )
            .child({
                // Where not even the actions' menu leaves it room, the path
                // is elided in its middle, its top directory and its file
                // name staying (`path_tail`), and where not even "…/" and the
                // name fit beside the actions, the name alone is elided in
                // its middle on their line, keeping its start and its
                // extension; the whole path is its tooltip and its
                // accessible name.
                let whole: SharedString = file
                    .map(|file| file.path().display().to_string())
                    .unwrap_or("File comparison".into())
                    .into();
                let shown = shown_compare_path(&whole, row.room, window);
                #[cfg(test)]
                COMPARE_PATH_SHOWN.with(|shown_path| {
                    *shown_path.borrow_mut() = Some((shown.clone(), whole.clone()))
                });
                // The line's own middle elision guards a measurement a
                // fraction of a pixel short.
                ellipsis_middle(
                    div()
                        .id("preview-file-path")
                        .debug_selector(|| "preview-file-path".into())
                        .flex_1()
                        .min_w_0(),
                )
                .role(Role::Label)
                .aria_label(whole.clone())
                .aria_value(whole)
                .text_size(crate::appearance::ui_text(12.))
                .font_weight(FontWeight::MEDIUM)
                .tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx))
                .child(shown)
            });
        if let Some(file) = file.filter(|_| row.actions == PathActions::Menu) {
            path_controls =
                path_controls.child(self.file_actions_menu(file, history_index, blame_index, cx));
        } else {
            path_controls = path_controls
                .children(file.map(|file| {
                    let mark = copy_feedback::Mark::new("copy-path", file.path());
                    let copy_mark = mark.clone();
                    copy_feedback::copy_button(mark, "", "Copy file path", cx)
                        .accessibility_label("Copy file path")
                        .on_click(move |_, window, cx| {
                            let path = copy_path.clone();
                            copy_feedback::copy(
                                window,
                                cx,
                                Some(copy_mark.clone()),
                                "file path",
                                path,
                            )
                        })
                }))
                .children(history_index.map(|index| {
                    button("file-history", "", "clock", false)
                        .debug_selector(|| "open-file-history".into())
                        .accessibility_label("File history")
                        .tooltip("File history · follow renames along the first parent")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_file_history(index, window, cx)
                        }))
                }));
        }
        if let Some(index) = blame_index.filter(|_| row.actions != PathActions::Menu) {
            const DETAIL: &str =
                "Line attribution and history; working files include uncommitted lines";
            // Blame keeps its label where the whole path fits beside it;
            // otherwise its icon, so the path is not cut for a label.
            let labelled = row.actions == PathActions::Labelled;
            let blame = if labelled {
                button("open-blame", "Blame", "", false).tooltip(DETAIL)
            } else {
                compact_control_name(
                    button("open-blame", "", "blame", false),
                    "open-blame",
                    "Blame",
                )
                .tooltip(format!("Blame · {DETAIL}"))
            };
            path_controls = path_controls.child(crate::in_frame::probed(
                blame.debug_selector(|| "open-blame".into()).on_click(
                    cx.listener(move |this, _, window, cx| this.open_blame(index, window, cx)),
                ),
                "open-blame",
            ));
        }
        // Keep the path and its actions together. At narrow widths or larger
        // interface sizes, modes form another row instead of crushing the path.
        let mut toolbar = div()
            .debug_selector(|| "compare-toolbar".into())
            .min_h(appearance::ui_size(42.))
            .flex_shrink_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(rgb(colors.border))
            .child(path_controls);
        // Beneath the preview, the file's status, modes and object IDs on one
        // line. Narrower than its line, the footer drops the object IDs first
        // and then truncates with an ellipsis; its tooltip keeps the whole
        // line. An image comparison draws it at its own foot, where it gives
        // way before the image's minimum ([`CompareFooter`]). Quick source
        // draws none: its one file's mode leads the information's
        // identities ("Mode 100644"), so nothing beneath the pane changes
        // as a file lands there, and an image's minimum gives way only to
        // its own labels (drawn beneath the pane, its line outlasted the
        // image).
        let mut footer = file.filter(|_| !quick_source).map(|file| {
            let short = format!(
                "{}   ·   {} → {}",
                file.status.label(),
                if file.old_mode == "000000" {
                    "absent"
                } else {
                    &file.old_mode
                },
                if file.new_mode == "000000" {
                    "absent"
                } else {
                    &file.new_mode
                },
            );
            let line = format!(
                "{short}   ·   {} → {}",
                file.old_oid.as_deref().map(short_oid).unwrap_or("—".into()),
                file.new_oid.as_deref().map(short_oid).unwrap_or("—".into())
            );
            let fits = cached_text_width(&FOOTER_LINE, &line, window, || {
                line_widths(&[(&line, appearance::ui_text(10.))], window)
            }) <= column - window.rem_size() * 1.5;
            let shown = if fits { line.clone() } else { short };
            let line = SharedString::from(line);
            let whole = line.clone();
            CompareFooter {
                element: div()
                    .id("compare-footer")
                    .debug_selector(|| "compare-footer".into())
                    .h(crate::appearance::ui_size(COMPARE_FOOTER_HEIGHT))
                    .flex_shrink_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .text_size(crate::appearance::ui_text(10.))
                    .text_color(rgb(colors.muted))
                    .border_t_1()
                    .border_color(rgb(colors.border))
                    .when(!fits, |footer| {
                        footer.tooltip(move |window, cx| {
                            Tooltip::new(whole.clone()).build(window, cx)
                        })
                    })
                    .child(crate::in_frame::probed(
                        div()
                            .debug_selector(|| "compare-footer-text".into())
                            .min_w_0()
                            .truncate()
                            .child(shown),
                        // Which line it shows, for tests.
                        if fits {
                            "compare-footer-line"
                        } else {
                            "compare-footer-short"
                        },
                    ))
                    .into_any_element(),
                line,
            }
        });
        // The editor the text pane shows, which draws no edge of its own, so
        // the pane rings its edge for it ([`Self::shown_text`]).
        // So does Quick source's pane while it holds focus with no text
        // (`GitTurtle::quick_source_holds_pane`), on the same edge.
        let text_focus = match self.shown_text() {
            Some(ShownText::Editor(editor)) => Some(editor.read(cx).focus_handle(cx)),
            _ => self
                .quick_source_holds_pane()
                .then(|| self.source_focus.clone()),
        };
        // Split's text, which shares its room with the footer
        // ([`split_room`]).
        let mut split = None;
        let content = if let Some(error) = &self.error {
            empty("Preview unavailable", error)
        } else if marked_working {
            // A marked tab's status is the last one read, beside the list's
            // "Changes unavailable": the preview says the mark and its way
            // back rather than "Working tree clean", "Choose a file" or the
            // file chosen before the mark.
            empty(
                crate::branch_actions::UNAVAILABLE_REASON,
                crate::branch_actions::UNAVAILABLE_WAY_BACK,
            )
        } else if file.is_none()
            && self.mode == WorkspaceMode::Working
            && self.loading.is_none()
            && self
                .header_status()
                .is_some_and(|status| status.entries.is_empty())
        {
            EmptyState::new(
                "working-preview-clean",
                empty_state::working_clean_line(self.header_status(), true),
            )
            .pane(cx)
        } else if file.is_none()
            && self.mode == WorkspaceMode::Working
            && self.working_status_unread()
        {
            // Beside a list that has no rows until the status is read, the
            // preview says the read as the list does, where it said "Choose
            // a file", or the Open's "Reading local history…", inviting a
            // choice from a list with none.
            EmptyState::new(
                "working-preview-reading",
                crate::workspace::READING_WORKING_TREE,
            )
            .pane(cx)
        } else if file.is_none() {
            empty(self.loading.unwrap_or("Choose a file"), CHOOSE_A_FILE)
        } else if let Some(content) = &self.content {
            match content.as_ref() {
                Content::Text {
                    patch,
                    diagrams,
                    markdown,
                    table,
                    structured,
                    ..
                } => {
                    let available = [
                        (TextMode::Unified, "Diff"),
                        (TextMode::Split, "Split"),
                        (TextMode::Before, "Before"),
                        (
                            TextMode::After,
                            if quick_source { "Source" } else { "After" },
                        ),
                        (TextMode::Diagrams, "Diagrams"),
                        (TextMode::Markdown, "Rendered"),
                        (TextMode::Table, "Table"),
                        (TextMode::Formatted, "Formatted"),
                    ]
                    .into_iter()
                    .filter(|&(mode, _)| {
                        !((quick_source
                            && !matches!(
                                mode,
                                TextMode::After
                                    | TextMode::Diagrams
                                    | TextMode::Markdown
                                    | TextMode::Table
                                    | TextMode::Formatted
                            ))
                            || (mode == TextMode::Diagrams && diagrams.is_none())
                            || (mode == TextMode::Markdown && markdown.is_none())
                            || (mode == TextMode::Table && table.is_none())
                            || (mode == TextMode::Formatted && structured.is_none()))
                    })
                    .collect::<Vec<_>>();
                    let names = available.iter().map(|(_, name)| *name).collect::<Vec<_>>();
                    // Narrower than the labelled group, the modes keep one
                    // row as a menu named by the current mode, as the review
                    // options keep theirs.
                    let collapsed =
                        column - window.rem_size() * 1.5 < text_modes_width(&names, window);
                    // Transfer focus cleanly when resizing hides the mode
                    // button strip behind the collapsed menu or restores it,
                    // so keyboard focus is never stranded on an unrendered control.
                    if collapsed {
                        if self
                            .text_mode_focus
                            .iter()
                            .any(|handle| handle.is_focused(window))
                        {
                            let target = self.text_mode_menu_focus.clone();
                            window.defer(cx, move |window, cx| {
                                target.focus(window, cx);
                            });
                        }
                    } else if self.text_mode_menu_focus.is_focused(window)
                        || self
                            .text_mode_focus
                            .iter()
                            .enumerate()
                            .any(|(index, handle)| {
                                handle.is_focused(window)
                                    && !available.iter().any(|(mode, _)| mode.index() == index)
                            })
                    {
                        let active = available
                            .iter()
                            .find(|(mode, _)| *mode == self.text_mode)
                            .or_else(|| available.first())
                            .map(|(mode, _)| self.text_mode_focus[mode.index()].clone());
                        if let Some(target) = active {
                            window.defer(cx, move |window, cx| {
                                target.focus(window, cx);
                            });
                        }
                    }
                    let mut modes = div()
                        .flex()
                        .flex_wrap()
                        .min_w_0()
                        .max_w(relative(1.))
                        .items_center()
                        .gap_0p5()
                        .p_0p5()
                        .rounded(appearance::ui_size(9.))
                        .bg(rgb(colors.subtle));
                    for &(mode, name) in available.iter().filter(|_| !collapsed) {
                        modes = modes.child(
                            button(name, name, "", self.text_mode == mode)
                                .track_focus(&self.text_mode_focus[mode.index()])
                                .debug_selector(move || name.into())
                                .toggled(self.text_mode == mode)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.choose_text_mode(mode, window, cx);
                                })),
                        );
                    }
                    toolbar = if collapsed {
                        let current = self.text_mode;
                        let label = available
                            .iter()
                            .find(|(mode, _)| *mode == current)
                            .map_or("Diff", |(_, name)| *name);
                        let owner = cx.entity().downgrade();
                        // On a row of its own the transparent menu gives its
                        // inset back to the toolbar's padding, so its label
                        // starts where the path's text does and its focus
                        // ring stays inside the column.
                        let own_row = !modes_share_the_path_row(
                            text_mode_menu_width(window),
                            column,
                            column_min,
                            window,
                        );
                        let menu = crate::in_frame::probed(
                            compact_control_label(
                                button("text-mode-menu", label, "", false)
                                    .track_focus(&self.text_mode_menu_focus),
                                "text-mode-menu",
                                format!("Comparison mode: {label}"),
                            ),
                            "text-mode-menu",
                        )
                        .debug_selector(|| "text-mode-menu".into())
                        .px(appearance::ui_size(TEXT_MODE_MENU_INSET))
                        .when(own_row, |menu| {
                            menu.ml(-appearance::ui_size(TEXT_MODE_MENU_INSET))
                        })
                        .dropdown_caret(true)
                        .tooltip(format!("Comparison mode · {}", names.join(", ")))
                        // Where focus is as a press opens the menu, before
                        // the menu takes it, which a choice acts on.
                        .capture_any_mouse_down({
                            let owner = owner.clone();
                            move |event, window, cx| {
                                if event.button == MouseButton::Left
                                    && let Some(app) = owner.upgrade()
                                {
                                    app.read(cx).note_mode_menu_press(window, cx);
                                }
                            }
                        })
                        .app_menu(move |menu, window, cx| {
                            // Built when opened; a choice acts on the page
                            // as it is then, as a mode button does, and on
                            // focus where it was as the menu opened, since
                            // the menu holds it while the choice acts. The
                            // note is taken here, once: the menu must not be
                            // built again while open, or the note is lost.
                            // A key-opened menu acts on none, even one a
                            // press the menu never answered left.
                            let note = owner
                                .upgrade()
                                .and_then(|app| app.read(cx).take_mode_menu_note())
                                .filter(|_| !window.last_input_was_keyboard());
                            available.iter().fold(menu, |menu, &(mode, name)| {
                                let owner = owner.clone();
                                let note = note.clone();
                                menu.item(
                                    PopupMenuItem::new(name).checked(mode == current).on_click(
                                        move |_, window, cx| {
                                            let _ = owner.update(cx, |this, cx| {
                                                if this.page == AppPage::Repository {
                                                    // Noted in this
                                                    // inspection, not one
                                                    // shown since.
                                                    let held = note.as_ref().is_some_and(|note| {
                                                        this.mode_menu_note_holds(note)
                                                    });
                                                    this.choose_text_mode_held(
                                                        mode, held, window, cx,
                                                    );
                                                }
                                            });
                                        },
                                    ),
                                )
                            })
                        });
                        if own_row {
                            toolbar.child(div().w_full().flex().child(menu))
                        } else {
                            toolbar.child(menu)
                        }
                    } else {
                        toolbar.child(crate::in_frame::probed(modes, "text-modes"))
                    };
                    let editor = match self.text_mode {
                        TextMode::Split
                        | TextMode::Diagrams
                        | TextMode::Markdown
                        | TextMode::Table => &None,
                        TextMode::Unified => &self.patch_editor,
                        TextMode::Before => &self.before_editor,
                        TextMode::After => &self.after_editor,
                        TextMode::Formatted => &self.formatted_editor,
                    };
                    if self.text_mode == TextMode::Markdown {
                        self.markdown_view.as_ref().map_or_else(
                            || empty("Loading rendered Markdown…", ""),
                            |view| div().size_full().child(view.clone()).into_any_element(),
                        )
                    } else if self.text_mode == TextMode::Diagrams {
                        diagrams.as_ref().map_or_else(
                            || {
                                empty(
                                    "No Mermaid diagrams",
                                    "Use the source tabs to inspect this file.",
                                )
                            },
                            |preview| self.render_rich_preview(preview, column, window, cx),
                        )
                    } else if self.text_mode == TextMode::Table {
                        table.as_ref().map_or_else(
                            || {
                                empty(
                                    "No tabular preview",
                                    "Use the source tabs to inspect this file.",
                                )
                            },
                            |comparison| {
                                crate::structured_view::render_tabular(
                                    comparison,
                                    quick_source,
                                    colors,
                                    &self.source_focus,
                                    &self.tabular_scroll,
                                    self.focus_ring.edge(&self.source_focus, rgb(colors.accent)),
                                )
                            },
                        )
                    } else if self.text_mode == TextMode::Formatted
                        && let Some(structured) = structured
                        && let Err(reason) = structured.display_text()
                    {
                        let title = format!("{} parse issue", structured.format.label());
                        let detail = format!(
                            "{reason}\n\nExact source and Git diff remain unchanged in the other tabs."
                        );
                        empty(&title, &detail)
                    } else if self.text_mode == TextMode::Split {
                        match &self.split_view {
                            Some(view) => {
                                split = Some(view.clone());
                                div().into_any_element()
                            }
                            None if self.loading.is_some() => {
                                empty("Loading split comparison…", "")
                            }
                            None => empty(
                                self.error
                                    .as_deref()
                                    .unwrap_or("Split comparison unavailable"),
                                "",
                            ),
                        }
                    } else if self.text_mode == TextMode::Unified && patch.is_empty() {
                        if self.review.options.hide_whitespace {
                            empty(
                                "No visible changes",
                                "Whitespace-only differences are hidden. Source tabs retain the exact content.",
                            )
                        } else {
                            empty("Content unchanged", "Only the file mode or path changed.")
                        }
                    } else if self.text_mode == TextMode::Unified
                        && let Some(view) = &self.patch_view
                    {
                        div().size_full().child(view.clone()).into_any_element()
                    } else if let Some(editor) = editor {
                        crate::editor_find::Editor::new(editor)
                            .h(relative(1.))
                            .readonly(true)
                            .bordered(false)
                            .aria_label(if quick_source {
                                "Read-only tracked source file"
                            } else {
                                "Read-only file comparison"
                            })
                            .text_size(crate::appearance::code_text())
                            .into_any_element()
                    } else {
                        empty("Loading text…", "")
                    }
                }
                Content::Images { old, new } => {
                    self.render_image_comparison(old, new, column, footer.take(), window, cx)
                }
                Content::Rich(preview) => self.render_rich_preview(preview, column, window, cx),
                Content::Conflict(_) => self.conflict_view.as_ref().map_or_else(
                    || empty("Loading conflict…", ""),
                    |view| div().size_full().child(view.clone()).into_any_element(),
                ),
                Content::Notice(message) => empty("File information", message),
            }
        } else {
            empty(self.loading.unwrap_or("No preview"), "")
        };
        let content = self.quick_source_pane(content);
        // Beneath a failing Git LFS side's line the comparison keeps its
        // rows and the line gives way first. Beside a Download row, which
        // keeps its height and must stay pressable, it keeps one row.
        let download_offered = self.lfs_download_offered();
        let lfs_floor = self.lfs_failure_sentence().is_some().then(|| {
            comparison_floor(
                if download_offered {
                    1.
                } else {
                    SPLIT_FIND_ROWS
                },
                window,
            )
        });
        // Split's room also holds its sides' headings. It asks for them and
        // its rows with Compare's footer above, and gives way in one order,
        // with or without a Download row: the line first, to its one line;
        // then the footer (`split_room`); the headings and the rows stay.
        // Where the column cannot hold them beneath the line at its least
        // and a Download row, which keeps its height, the room takes what
        // the column leaves it and no more, its headings first, and its
        // text what remains: at 18 pt in a 461 × 490 window, with no floor
        // there, the line kept all its lines and left Split a strip 9
        // device pixels tall with no heading's words, and at 461 × 440, its
        // headings kept whole as its least, the room ran 4 px under the
        // status bar.
        let split_basis = lfs_floor.map(|floor| {
            let heading =
                window.pixel_snap(appearance::ui_size(crate::split_diff::SIDE_HEADING_HEIGHT));
            let footer_room = footer.as_ref().map_or(px(0.), |_| {
                window.pixel_snap(appearance::ui_size(COMPARE_FOOTER_HEIGHT))
            });
            floor + heading + footer_room
        });
        // The whole rows Split's room keeps beneath its headings before the
        // footer gives way: three beneath the line alone, and one beside a
        // Download row, whose sentence or the line gives way first
        // (`split_room`).
        let split_rows = (download_offered || lfs_floor.is_some()).then_some(if download_offered {
            1.
        } else {
            SPLIT_FIND_ROWS
        });
        let text_shown = matches!(self.content.as_deref(), Some(Content::Text { .. }))
            && !self.blame.is_visible()
            && !matches!(
                self.text_mode,
                TextMode::Diagrams | TextMode::Markdown | TextMode::Table | TextMode::Formatted
            );
        let review_shown = text_shown && !quick_source;
        // Why a working file's lines cannot be staged one by one, beneath
        // its text.
        let reason = self
            .content
            .as_ref()
            .and_then(|content| match content.as_ref() {
                Content::Text {
                    partial_unavailable,
                    ..
                } if self.mode == WorkspaceMode::Working => {
                    partial_unavailable.as_deref().map(SharedString::from)
                }
                _ => None,
            });
        let muted = colors.muted;
        // Beside a Download row, Diff, Before, After and Split lay the row,
        // the review options and the comparison out for the room the line
        // leaves them in the frame they are drawn ([`DownloadRegion`]), from
        // heights measured only where what they follow from changed
        // ([`Self::download_heights`]).
        let region = (text_shown && download_offered).then(|| {
            let heights =
                self.download_heights(column, review_shown, reason.as_ref(), muted, window, cx);
            let heading = if split.is_some() {
                window.pixel_snap(appearance::ui_size(crate::split_diff::SIDE_HEADING_HEIGHT))
            } else {
                px(0.)
            };
            DownloadRegion {
                owner: cx.entity().downgrade(),
                column,
                heights,
                review: review_shown.then(|| self.render_text_review(column, window, cx)),
                floor: comparison_floor(1., window) + heading,
                name: match self.text_mode {
                    TextMode::Before => "Before",
                    TextMode::After if quick_source => "Source",
                    TextMode::After => "After",
                    _ => "Diff",
                },
            }
        });
        div()
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(rgb(colors.canvas))
            .child(crate::in_frame::probed(toolbar, "compare-toolbar"))
            .children(self.render_lfs_failure_line(window, cx))
            .when(region.is_none(), |el| {
                el.child(self.render_lfs_download_actions(column, false, window, cx))
                    .when(review_shown, |el| {
                        el.child(self.render_text_review(column, window, cx))
                    })
            })
            .map(|column| {
                // The text holding keyboard focus rings the pane's own edge,
                // over its lines, so none of them moves.
                let edge = text_focus
                    .and_then(|focus| self.focus_ring.edge(&focus, rgb(colors.accent)))
                    .map(|edge| {
                        edge.debug_selector(|| "compare-text-ring".into())
                            .into_any_element()
                    });
                if let Some(region) = region {
                    return column
                        .child(region.render(content, split, edge, reason, muted, footer, window));
                }
                match split {
                    // Laid out for the room it shares with the footer in the
                    // frame it is drawn, where the footer gives way to Find.
                    Some(view) => {
                        let room = crate::in_frame::in_frame(move |bounds, window, cx| {
                            split_room(
                                view,
                                edge,
                                (reason, None),
                                muted,
                                footer,
                                split_rows,
                                false,
                                bounds,
                                window,
                                cx,
                            )
                        })
                        .named("compare-split-room");
                        match split_basis {
                            Some(basis) => column.child(
                                div()
                                    .flex_grow(1.)
                                    .flex_basis(basis)
                                    .flex_shrink(1.)
                                    .min_h(px(0.))
                                    .flex()
                                    .flex_col()
                                    .child(room),
                            ),
                            None => column.child(room),
                        }
                    }
                    None => column
                        .child(
                            preview_content(content, edge)
                                .when_some(lfs_floor, |pane, floor| pane.min_h(floor)),
                        )
                        .children(reason.map(|reason| partial_reason(reason, muted)))
                        .children(footer.map(|footer| footer.element)),
                }
            })
            .into_any_element()
    }
}

/// Compare's Download row, its review options and the comparison beneath
/// them in Diff, Before, After and Split, laid out for the room a failing
/// side's line above leaves them in the frame they are drawn, which give
/// way in one order: the row's sentence (`lfs_download::download_row`);
/// then Compare's footer, its words kept in the comparison's accessible
/// description; then the buttons' word "Download", so two buttons that
/// stack with it share a line without it, the footer coming back wherever
/// the room then holds it with a whole row; and only then do they stack,
/// the comparison keeping at least one whole row, beneath Split's headings
/// there. Beside two stacked buttons at 18 pt in a 461 px wide window the
/// footer took the comparison's last row below 480 px tall, leaving Diff
/// none at 440 px. Its parts' heights are measured only where what they
/// follow from changes ([`GitTurtle::download_heights`]), and it builds the
/// row once, in the form it draws.
struct DownloadRegion {
    /// The window, which builds the row in the form the region chooses.
    owner: WeakEntity<GitTurtle>,
    /// The column's width, which the row is built for.
    column: Pixels,
    /// What its parts take, as laid out in the column.
    heights: DownloadHeights,
    /// The review options, where they are drawn.
    review: Option<AnyElement>,
    /// What the comparison keeps: one whole row, beneath Split's headings.
    floor: Pixels,
    /// The mode the comparison is shown in, which names it once it carries
    /// the footer's words.
    name: &'static str,
}

/// The heights of a Download row's region's parts, as laid out in Compare's
/// column ([`GitTurtle::download_heights`]).
#[derive(Clone, Copy)]
pub(super) struct DownloadHeights {
    /// The row with its buttons' word, and without it.
    rows: [Pixels; 2],
    /// The review options, where they are drawn, else none.
    review: Pixels,
    /// The reason the text's lines cannot be staged, where it is drawn,
    /// else none.
    reason: Pixels,
}

/// What a Download row's region's heights follow from
/// ([`GitTurtle::download_heights`]): the interface font and sizes, the
/// window's scale factor, the column's width, what the row is built from
/// (`lfs_download::CompareRow`), what the review options say, where they
/// are drawn, and the reason beneath the text. Never the room's height,
/// which only the region's arithmetic reads, in the frame it is drawn.
#[derive(Clone, PartialEq)]
struct DownloadHeightsKey {
    line: LineKey,
    scale: u32,
    column: u32,
    /// Its Quick source, which the row's labels need, `review` already
    /// tells apart here: the region draws the options exactly outside it.
    row: crate::lfs_download::CompareRow,
    /// The options and whether the review is unavailable, which choose its
    /// labels and caption.
    review: Option<(crate::text_review::Options, bool)>,
    reason: Option<SharedString>,
}

thread_local! {
    /// The heights Download rows' regions lay their parts out at, for each
    /// of the few keys drawn lately ([`DownloadHeightsKey`]).
    static DOWNLOAD_HEIGHTS: RefCell<Measured<DownloadHeightsKey, DownloadHeights>> =
        const { RefCell::new(Measured::new()) };
}

/// Empties [`DOWNLOAD_HEIGHTS`], for a test that counts what a Download
/// row's region measures: a GPUI test's seeds share the thread and its
/// cache.
#[cfg(test)]
pub(crate) fn forget_download_heights() {
    DOWNLOAD_HEIGHTS.with_borrow_mut(|kept| *kept = Measured::new());
}

impl GitTurtle {
    /// The heights a Download row's region lays its parts out at in a
    /// column `column` wide: the row with its buttons' word and without it,
    /// the review options where `review_shown`, and the `reason` the text's
    /// lines cannot be staged, its text `muted`. Each is laid out as a root
    /// to measure it, built for that alone, which beside the row once cost
    /// every Compare frame 142–177 µs of the UI thread's time, scrolls and
    /// resizes alike (release, 2026-11-10); so they are measured again only
    /// where what they follow from changes ([`DownloadHeightsKey`]), and a
    /// frame that changes none of it, as each of a scroll, measures nothing.
    /// The key is read from this frame's inputs and a new one is measured
    /// in this frame, so the form the region draws never follows a frame
    /// before's layout and asks for no other frame.
    pub(super) fn download_heights(
        &self,
        column: Pixels,
        review_shown: bool,
        reason: Option<&SharedString>,
        muted: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DownloadHeights {
        let key = DownloadHeightsKey {
            line: LineKey::current(window),
            scale: window.scale_factor().to_bits(),
            column: f32::from(column).to_bits(),
            row: self.lfs_download_row(),
            review: review_shown.then(|| (self.review.options, self.review_unavailable())),
            reason: reason.cloned(),
        };
        DOWNLOAD_HEIGHTS.with_borrow_mut(|kept| {
            *kept.get(key, |_| {
                let mut row = |short| {
                    let row = self.render_lfs_download_actions(column, short, window, cx);
                    crate::in_frame::measured_height(row, column, window, cx)
                };
                let rows = [row(false), row(true)];
                let review = if review_shown {
                    let review = self.render_text_review(column, window, cx);
                    crate::in_frame::measured_height(review, column, window, cx)
                } else {
                    px(0.)
                };
                let reason = reason.map_or(px(0.), |reason| {
                    let reason = partial_reason(reason.clone(), muted);
                    crate::in_frame::measured_height(reason, column, window, cx)
                });
                DownloadHeights {
                    rows,
                    review,
                    reason,
                }
            })
        })
    }
}

impl DownloadRegion {
    /// The region holding `content`, or Split's `split` view, with the
    /// `reason` its lines cannot be staged and `footer`.
    #[expect(clippy::too_many_arguments)]
    pub(super) fn render(
        self,
        content: AnyElement,
        split: Option<Entity<crate::split_diff::SplitView>>,
        edge: Option<AnyElement>,
        reason: Option<SharedString>,
        muted: u32,
        footer: Option<CompareFooter>,
        window: &Window,
    ) -> Div {
        let Self {
            owner,
            column,
            heights:
                DownloadHeights {
                    rows: [full_height, short_height],
                    review: review_height,
                    reason: reason_height,
                },
            review,
            floor,
            name,
        } = self;
        let footer_height = footer.as_ref().map_or(px(0.), |_| {
            window.pixel_snap(appearance::ui_size(COMPARE_FOOTER_HEIGHT))
        });
        let device = px(1. / window.scale_factor());
        #[cfg(test)]
        DOWNLOAD_ROWS.set(Some([full_height, short_height]));
        let region = crate::in_frame::in_frame(move |bounds, window, cx| {
            // Beside the row with its word, the room the comparison has,
            // less half a device pixel, as every length here stands on a
            // whole one.
            let room = bounds.size.height - full_height - review_height - reason_height;
            let holds = |room: Pixels, need: Pixels| room >= need - device / 2.;
            // The first of these that leaves the comparison its floor: the
            // row with its word and the footer; the row alone, the footer
            // given way; the row without its word, where its going lets
            // the buttons share a line, and the footer, which stays
            // wherever the room holds it with a whole row; and that row
            // alone. In a column that stacks the buttons without their word
            // too, as Compare's 243.5 px one at 18 pt in a 461 px window
            // does, the word stays. Once the footer had given way before
            // the word, it stayed away where the word's going left room
            // for it: at 18 pt, scale 1.2, in an 829 × 490 window, Split
            // left 122.5 px to its headings and a row, 109.67 px with the
            // footer.
            let shortens = short_height < full_height;
            let (short_shown, footer_stays) =
                if footer.is_some() && holds(room, floor + footer_height) {
                    (false, true)
                } else if !shortens || holds(room, floor) {
                    (false, false)
                } else {
                    let room = room + full_height - short_height;
                    (true, footer.is_some() && holds(room, floor + footer_height))
                };
            // The row in the form drawn, built once in the frame.
            let row = owner
                .update(cx, |this, cx| {
                    this.render_lfs_download_actions(column, short_shown, window, cx)
                })
                .unwrap_or_else(|_| div().into_any_element());
            let body = match split {
                Some(view) => div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        crate::in_frame::in_frame(move |bounds, window, cx| {
                            split_room(
                                view,
                                edge,
                                (reason, Some(reason_height)),
                                muted,
                                footer,
                                Some(1.),
                                !footer_stays,
                                bounds,
                                window,
                                cx,
                            )
                        })
                        .named("compare-split-room"),
                    )
                    .into_any_element(),
                None => {
                    let (footer, described) = match footer {
                        Some(footer) if !footer_stays => (None, Some(footer.line)),
                        footer => (footer.map(|footer| footer.element), None),
                    };
                    // A group in every layout, as Split's is, so its text
                    // keeps its place as the footer comes and goes.
                    let comparison = div()
                        .id("text-comparison")
                        .size_full()
                        .role(Role::Group)
                        .when_some(described, |group, line| {
                            note_compact_label("text-comparison", &line);
                            group
                                .aria_label(format!("{name} comparison"))
                                .aria_description(line)
                        })
                        .child(content)
                        .into_any_element();
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(preview_content(comparison, edge))
                        .children(reason.map(|reason| partial_reason(reason, muted)))
                        .children(footer)
                        .into_any_element()
                }
            };
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(row)
                .children(review)
                .child(body)
                .into_any_element()
        })
        .named("compare-download-region");
        // It asks for the row with its word, the options, a whole row and
        // the footer, and gives that back only once the line above, which
        // gives way first (`GIVES_FIRST`), stands at its least, taking what
        // the column leaves it and no more.
        div()
            .flex_grow(1.)
            .flex_basis(full_height + review_height + reason_height + floor + footer_height)
            .flex_shrink(1.)
            .min_h(px(0.))
            .flex()
            .flex_col()
            .child(region)
    }
}

/// The pane Compare's preview draws `content` in, ringed by `edge` where
/// its text holds keyboard focus.
fn preview_content(content: AnyElement, edge: Option<AnyElement>) -> Div {
    div()
        .debug_selector(|| "preview-content".into())
        .relative()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .child(content)
        .children(edge)
}

/// Why a working file's lines cannot be staged one by one, beneath its text.
fn partial_reason(reason: SharedString, muted: u32) -> Div {
    div()
        .px_3()
        .py_2()
        .text_size(crate::appearance::ui_text(11.))
        .text_color(rgb(muted))
        .child(reason)
}

/// The code editor's line height, as a multiple of its text size (the
/// kit's `EDITOR_LINE_HEIGHT`), which GPUI rounds to a whole pixel.
pub(super) const CODE_LINE_HEIGHT: f32 = 1.5;

/// The code editor's padding above and below its lines, which no line is
/// drawn in (the kit's medium field's `input_py`, at every text size), and
/// which layout draws on its whole device pixel, halves toward zero.
const CODE_PADDING: Pixels = px(8.);

/// The fewest whole rows of Split's text Compare's footer leaves in view
/// beneath an open Find bar before it gives way.
const SPLIT_FIND_ROWS: f32 = 3.;

#[cfg(test)]
thread_local! {
    /// The open Find bar's height [`split_room`] last reckoned with, for a
    /// test.
    pub(crate) static SPLIT_FIND_BAR: std::cell::Cell<Option<Pixels>> =
        const { std::cell::Cell::new(None) };
    /// The heights of the Download row with its buttons' word and without
    /// it [`DownloadRegion`] last chose between, for a test.
    pub(crate) static DOWNLOAD_ROWS: std::cell::Cell<Option<[Pixels; 2]>> =
        const { std::cell::Cell::new(None) };
}

/// Split's text, `view`, with the reason its lines cannot be staged and
/// Compare's footer beneath it, laid out for the room they share in the
/// frame it is drawn, `bounds`. While Split's Find is open its bar stands
/// across both sides above their text, and the footer gives way wherever it
/// would leave fewer than [`SPLIT_FIND_ROWS`] whole rows of the text in
/// view, as an image comparison's footer gives way to the image's minimum
/// ([`CompareFooter`]): in a 461 × 490 window at 18 pt the bar's two lines
/// left two rows and the top of a third above it. Its words stay in the
/// accessible description of the comparison's group, which is named only
/// while it carries them, as an image comparison keeps them in the image's;
/// it comes back as Find closes or the room grows. `rows`, where it is
/// given, is how many whole rows the room keeps beneath its headings before
/// the footer gives way by the same reckoning, the headings in the bar's
/// place: three where a failing Git LFS side's line stands above the room
/// alone, which holds them first, once the line has given way to its one
/// line, and one beside a Download row, once its sentence, or the line
/// beside it, has given way. Kept, the footer ran past the column, 9 px
/// under the status bar, beneath the line, and beside two stacked Download
/// buttons it left the text no whole row, both at 18 pt in a 461 × 490
/// window. Where `given_way`, the footer has given way already, as a
/// Download row's region decides it ([`DownloadRegion`]), which passes the
/// `reason`'s height it keeps, `reason_height`, measured only where what it
/// follows from changes ([`GitTurtle::download_heights`]); without it the
/// reason is measured in the frame it is drawn.
#[expect(clippy::too_many_arguments)]
fn split_room(
    view: Entity<crate::split_diff::SplitView>,
    edge: Option<AnyElement>,
    (reason, reason_height): (Option<SharedString>, Option<Pixels>),
    muted: u32,
    footer: Option<CompareFooter>,
    rows: Option<f32>,
    given_way: bool,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let width = bounds.size.width;
    let editors = view.read(cx).editors().clone();
    let bar = footer
        .as_ref()
        .and_then(|_| crate::editor_find::shared_bar_height(&editors, width, window, cx));
    #[cfg(test)]
    SPLIT_FIND_BAR.set(bar);
    let device_pixel = px(1. / window.scale_factor());
    let footer_height = window.pixel_snap(appearance::ui_size(COMPARE_FOOTER_HEIGHT));
    let reason_height = reason_height.unwrap_or_else(|| {
        reason.clone().map_or(px(0.), |reason| {
            crate::in_frame::measured_height(partial_reason(reason, muted), width, window, cx)
        })
    });
    // What stands above the text, the rows the footer leaves it and how much
    // beyond them it needs: with the bar, a device pixel short of the rows,
    // as layout may draw the text's edges, takes the footer away; beneath
    // the headings every length is on a whole device pixel, so only a real
    // shortage, less half a pixel, does.
    let above = match bar {
        Some(bar) => Some((bar, SPLIT_FIND_ROWS, device_pixel)),
        None if footer.is_some() => rows.map(|rows| {
            (
                window.pixel_snap(appearance::ui_size(crate::split_diff::SIDE_HEADING_HEIGHT)),
                rows,
                -device_pixel / 2.,
            )
        }),
        None => None,
    };
    let gives_way = given_way
        || above.is_some_and(|(above, rows, spare)| {
            let line = (appearance::code_text() * CODE_LINE_HEIGHT).round();
            // The padding as drawn: reckoned at the raw 8 px, drawn on 10 device
            // pixels at scale 1.2, the footer stayed with 0.17 px to spare
            // beyond the rows, a fifth of the device pixel below.
            let padding = window.pixel_snap(CODE_PADDING);
            let text = bounds.size.height - reason_height - footer_height - above - padding * 2.;
            text < line * rows + spare
        });
    let (footer, described) = match footer {
        Some(footer) if gives_way => (None, Some(footer.line)),
        footer => (footer.map(|footer| footer.element), None),
    };
    // Labels give way before content (DESIGN.md, "One responsive order"):
    // where the room left to the sides holds a whole row but not their
    // headings with it, the headings give way, each side's accessible name
    // saying which side it is, and where it holds no whole row they take
    // its height, never cut. Kept whole, at 18 pt in a 461 × 440 window
    // beside a failing side's line and a Download row, the headings took
    // 41.5 px of a 37.5 px room, cut, and left the text none, though one
    // row is 34 px.
    let room =
        bounds.size.height - reason_height - footer.as_ref().map_or(px(0.), |_| footer_height);
    let heading = window.pixel_snap(appearance::ui_size(crate::split_diff::SIDE_HEADING_HEIGHT));
    let row = comparison_floor(1., window);
    let holds = |need: Pixels| room >= need - device_pixel / 2.;
    view.read(cx).fit_headings(if holds(heading + row) {
        crate::split_diff::Headings::Whole
    } else if holds(row) {
        crate::split_diff::Headings::GivenWay
    } else {
        crate::split_diff::Headings::Room(room.max(px(0.)))
    });
    // A group in every layout, so its texts keep their place in the
    // accessibility tree as the footer comes and goes.
    let comparison = div()
        .id("split-comparison")
        .size_full()
        .role(Role::Group)
        .when_some(described, |group, line| {
            note_compact_label("split-comparison", &line);
            group.aria_label("Split comparison").aria_description(line)
        })
        .child(view)
        .into_any_element();
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(preview_content(comparison, edge))
        .children(reason.map(|reason| partial_reason(reason, muted)))
        .children(footer)
        .into_any_element()
}

/// How the inspector's "Changed files" header shares its row. The count comes
/// first, drawn whole or not at all, and the label is drawn whole beside it or
/// not at all, its words then in the count's tooltip and accessible name
/// (DESIGN.md, "One responsive order": labels go, the count stays), so as the
/// inspector narrows the label leaves, then the count, and neither is cut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FilesHeader {
    pub(super) label: bool,
    pub(super) count: bool,
    /// Whether the file rows below show their status words.
    pub(super) status: bool,
}

impl FilesHeader {
    /// The header of an inspector at least its tight minimum wide, where the
    /// label and count fit whole at every interface size.
    pub(crate) const WHOLE: Self = Self {
        label: true,
        count: true,
        status: true,
    };

    /// The header of an inspector the window pins `width` wide, holding
    /// `count` changed files, measured from the interface font at the
    /// interface size and the header's medium weight: the inspector's 1 px
    /// left border and the file list's 1 px right border, the row's `px_3` on
    /// either side and its 15 px icon, then the count, its text between
    /// `px_1p5` on either side, and the label, each `gap_2` after what
    /// precedes it.
    pub(super) fn within(width: Pixels, count: &str, window: &Window) -> Self {
        let rem = window.rem_size();
        let gap = rem * 0.5;
        let room = width - px(2.) - rem * 1.5 - px(15.);
        let count = gap
            + rem * 0.75
            + cached_text_width(&FILES_COUNT, count, window, || {
                shaped_width(count, appearance::ui_text(10.), FontWeight::MEDIUM, window).ceil()
            });
        let shows_count = count <= room;
        // A file row has the same borders and inset, its 26 px status tile
        // and then the name, `gap_2` after it. The status word, between
        // `px_1` on either side and `gap_2` after the name, stays where the
        // name keeps at least the widest word's width beside it.
        let word = rem * 0.25 * 2.
            + cached_width(&STATUS_WORDS, &LineKey::current(window), || {
                ["New", "Deleted", "Renamed", "Type", "Modified"]
                    .into_iter()
                    .map(|word| line_widths(&[(word, appearance::ui_text(10.))], window))
                    .fold(px(0.), Pixels::max)
            });
        let name = width - px(2.) - rem * 1.5 - px(26.) - gap;
        Self {
            label: shows_count && room - count - gap >= files_label_width(window),
            count: shows_count,
            status: name - gap - word >= word,
        }
    }
}

/// A changed file's row ID: the entry it shows, by its paths, rather than
/// its place in the commit's list, so the window's accessibility tree keeps
/// one node for each file as another commit's files or the same commit's
/// read again replace the list, taking nodes away and adding others rather
/// than renaming them, as Keyboard Shortcuts' rows are kept
/// (`shortcuts::HelpRow::id`). The paths' bytes are hashed as Git gave them,
/// so the ID costs no allocation as each frame lays the rows out; its debug
/// selector is still its place.
pub(super) fn changed_file_id(file: &FileChange) -> ElementId {
    use std::hash::{Hash, Hasher};
    fn bytes(path: &Option<std::path::PathBuf>) -> Option<&[u8]> {
        path.as_deref()
            .map(|path| path.as_os_str().as_encoded_bytes())
    }
    let mut paths = std::hash::DefaultHasher::new();
    (bytes(&file.old_path), bytes(&file.new_path)).hash(&mut paths);
    ElementId::NamedInteger("changed-file".into(), paths.finish())
}

/// A History changed file's menu, which a right-click on its row and
/// Shift-F10 or the Menu key on the highlighted row open alike. File history
/// opens only while the repository and commit the menu was built for are
/// still those shown and the file is still among their changed files.
#[expect(clippy::too_many_arguments)]
fn changed_file_menu(
    menu: PopupMenu,
    owner: WeakEntity<GitTurtle>,
    repository: Option<PathBuf>,
    file: FileChange,
    commit: Option<String>,
    paused: bool,
    wait: Option<native_accessibility::MenuWait>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let menu = menu.item(PopupMenuItem::new("File history…").on_click({
        let owner = owner.clone();
        let repository = repository.clone();
        let file = file.clone();
        let commit = commit.clone();
        move |_, window, cx| {
            let _ = owner.update(cx, |this, cx| {
                if this.path == repository
                    && this.changed_file_revision(&file) == commit
                    && let Some(index) = this.files.iter().position(|candidate| candidate == &file)
                {
                    this.open_file_history(index, window, cx);
                }
            });
        }
    }));
    menu.submenu("More", window, cx, move |mut sub, _, _| {
        sub = sub.item(PopupMenuItem::new("Blame…").on_click({
            let owner = owner.clone();
            let repository = repository.clone();
            let file = file.clone();
            let commit = commit.clone();
            move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    if this.path == repository
                        && this.changed_file_revision(&file) == commit
                        && let Some(index) =
                            this.files.iter().position(|candidate| candidate == &file)
                    {
                        this.open_blame(index, window, cx);
                    }
                });
            }
        }));
        sub = sub.separator();
        {
            let owner_e = owner.clone();
            let repo_e = repository.clone();
            let path_e = file.path().to_owned();
            sub = sub.item(
                PopupMenuItem::new("Open in editor").on_click(move |_, window, cx| {
                    let _ = owner_e.update(cx, |this, cx| {
                        if this.path == repo_e && this.page == AppPage::Repository {
                            this.open_repo_file_in_editor(path_e.clone(), None, window, cx);
                        }
                    });
                }),
            );
        }
        {
            let owner_r = owner.clone();
            let repo_r = repository.clone();
            let path_r = file.path().to_owned();
            let reveal_label = if cfg!(target_os = "macos") {
                "Reveal in Finder"
            } else {
                "Reveal in file manager"
            };
            sub = sub.item(
                PopupMenuItem::new(reveal_label).on_click(move |_, window, cx| {
                    let _ = owner_r.update(cx, |this, cx| {
                        if this.path == repo_r && this.page == AppPage::Repository {
                            this.reveal_repo_file_in_manager(path_r.clone(), window, cx);
                        }
                    });
                }),
            );
        }
        {
            let copy_path = file.path().to_string_lossy().into_owned();
            sub = sub.item(
                PopupMenuItem::new("Copy path").on_click(move |_, window, cx| {
                    copy_feedback::copy(window, cx, None, "file path", copy_path.clone());
                }),
            );
        }
        if let Some(oid) = &commit {
            let owner_rs = owner.clone();
            let repo_rs = repository.clone();
            let path_rs = file.path().to_owned();
            let oid = oid.clone();
            sub = sub.separator().item(
                native_accessibility::waiting_item("Restore file to this revision…", paused, wait)
                    .on_click(move |_, window, cx| {
                        let _ = owner_rs.update(cx, |this, cx| {
                            if this.path == repo_rs && this.page == AppPage::Repository {
                                this.open_restore_file(oid.clone(), path_rs.clone(), window, cx);
                            }
                        });
                    }),
            );
        }
        sub
    })
}

/// The widest of the parents' labelled controls, `labels`: the shared
/// `button` helper's 10 px of padding either side of its label. Laid out
/// again only when the labels, the font or the sizes change.
fn parent_controls_width(labels: &[String], window: &Window) -> Pixels {
    cached_text_width(&PARENT_LABELS, &labels.join("\n"), window, || {
        labels
            .iter()
            .map(|label| line_widths(&[(label, appearance::ui_text(12.))], window))
            .fold(px(0.), Pixels::max)
    }) + appearance::ui_size(20.)
}

/// "Changed files" whole, at the header's 11 pt medium.
pub(super) fn files_label_width(window: &Window) -> Pixels {
    cached_width(&FILES_LABEL, &LineKey::current(window), || {
        shaped_width(
            FILES_LABEL_TEXT,
            appearance::ui_text(11.),
            FontWeight::MEDIUM,
            window,
        )
        .ceil()
    })
}

/// The inspector's file list heading.
const FILES_LABEL_TEXT: &str = "Changed files";

impl GitTurtle {
    /// How the comparison path's row lays out its actions in a preview
    /// `column` wide whose narrowest is `column_min`, so the whole path,
    /// `path`, keeps its room before they keep theirs (DESIGN.md, "One
    /// responsive order"). The row is what the toolbar gives the path: all of
    /// it where the text modes (`modes`) wrap below it or there are none, less
    /// a Working file's area badge, then Copy path, File history (`history`)
    /// and Blame (`blame`), `gap_1` apart. Blame keeps its label where the
    /// path fits beside it, the actions keep their icons where it fits beside
    /// those, and otherwise, where two or more would fold, they fold into one
    /// File actions menu. The path takes what they leave it on their one
    /// line whatever its length, so the toolbar keeps one height for every
    /// file and Compare's minimum counts every row it draws
    /// ([`Self::compare_toolbar_minimum`]): where "…/" and the file name did
    /// not fit beside File actions, the control wrapped onto a row of its own
    /// that the minimum left out.
    pub(super) fn path_actions(
        &self,
        path: &str,
        history: bool,
        blame: bool,
        modes: bool,
        (column, column_min): (Pixels, Pixels),
        window: &Window,
    ) -> PathRow {
        let rem = window.rem_size();
        let room = column - rem * 1.5;
        let control = appearance::ui_size(28.);
        let gap = rem * 0.25;
        let allotment =
            appearance::ui_size(220.).min((column_min - appearance::ui_size(19.5)).max(px(0.)));
        let labelled_modes = text_modes_width(&["Diff", "Split", "Before", "After"], window);
        let row = if modes
            && labelled_modes <= room
            && allotment + rem * 0.375 + labelled_modes <= room
        {
            room - rem * 0.375 - labelled_modes
        } else {
            room
        };
        let working = self.mode == WorkspaceMode::Working;
        let badge = self
            .working_selected
            .filter(|_| working)
            .map_or(px(0.), |(_, area)| {
                let word = if area == gitturtle_core::ChangeArea::Staged {
                    "Staged"
                } else {
                    "Unstaged"
                };
                rem * 0.5 * 2.
                    + cached_text_width(&AREA_BADGE, word, window, || {
                        line_widths(&[(word, appearance::ui_text(10.))], window)
                    })
                    + rem * 0.25
            });
        let needed = cached_text_width(&COMPARE_PATH, path, window, || {
            shaped_width(path, appearance::ui_text(12.), FontWeight::MEDIUM, window).ceil()
        });
        // Copy path, then File history and Blame where the page offers them.
        let count = 1 + usize::from(history) + usize::from(blame);
        let icons = (control + gap) * count as f32;
        let room = row - badge;
        // The path takes what its actions leave it on their one line, so
        // the row keeps one height whatever the file's name.
        let fit = |actions, beside: Pixels| PathRow {
            actions,
            room: beside,
        };
        if blame {
            let label = cached_width(&BLAME_LABEL, &LineKey::current(window), || {
                line_widths(&[("Blame", appearance::ui_text(12.))], window)
            }) + appearance::ui_size(20.);
            if room - (icons - control + label) >= needed {
                return fit(PathActions::Labelled, room - (icons - control + label));
            }
        }
        if room - icons >= needed || count < 2 {
            fit(PathActions::Icons, room - icons)
        } else {
            fit(PathActions::Menu, room - control - gap)
        }
    }

    /// Copy file path, File history and Blame folded into one 28 px control
    /// showing the overflow chevrons ("»"), where the whole path does not fit
    /// beside them as icons (`path_actions`): named "File actions", its
    /// tooltip leading with that name and listing them, its menu acting only
    /// on the file it was built for while Compare still shows it. The
    /// chevrons are macOS's toolbar overflow, which this fold is: the
    /// more-actions dots belong to the inspector's Actions in the same row,
    /// and two controls with the dots side by side read as one control drawn
    /// twice. A copy chosen there confirms on this control, as the branch
    /// picker confirms a switch: the check takes the chevrons' place and its
    /// tooltip reads Copied, with its name unchanged.
    pub(super) fn file_actions_menu(
        &self,
        file: &FileChange,
        history: Option<usize>,
        blame: Option<usize>,
        cx: &Context<Self>,
    ) -> AnyElement {
        const NAME: &str = "File actions";
        let mark = copy_feedback::Mark::new("file-actions-menu", file.path());
        let copied = copy_feedback::confirmed(&mark, cx);
        let symbol = if copied { "check" } else { "overflow" };
        #[cfg(test)]
        note_control_icon(&"file-actions-menu".into(), &format!("icons/{symbol}.svg"));
        let names = ["Copy file path"]
            .into_iter()
            .chain(history.map(|_| "File history"))
            .chain(blame.map(|_| "Blame"))
            .collect::<Vec<_>>()
            .join(", ");
        let (owner, repository) = (cx.entity().downgrade(), self.path.clone());
        let target = file.path().to_path_buf();
        let text = file.path().to_string_lossy().into_owned();
        compact_control_name(
            button("file-actions-menu", "", "", false).child(
                div()
                    .debug_selector(|| "file-actions-more".into())
                    .flex()
                    .child(control_icon(symbol)),
            ),
            "file-actions-menu",
            NAME,
        )
        .debug_selector(|| "file-actions-menu".into())
        .tooltip(if copied {
            copy_feedback::COPIED.to_owned()
        } else {
            format!("{NAME} · {names}")
        })
        .app_menu(move |menu, _, _| {
            let (mark, text) = (mark.clone(), text.clone());
            let mut menu = menu.item(PopupMenuItem::new("Copy file path").on_click(
                move |_, window, cx| {
                    copy_feedback::copy(window, cx, Some(mark.clone()), "file path", text.clone())
                },
            ));
            let actions: [(Option<usize>, &str, FileAction); 2] = [
                (history, "File history…", GitTurtle::open_file_history),
                (blame, "Blame", GitTurtle::open_blame),
            ];
            for (index, label, action) in actions {
                let Some(index) = index else {
                    continue;
                };
                let (owner, repository, target) =
                    (owner.clone(), repository.clone(), target.clone());
                menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        if this.shows_file(&repository, &target, index) {
                            action(this, index, window, cx);
                        }
                    });
                }));
            }
            menu
        })
        .into_any_element()
    }

    /// Whether Compare still shows the file at `path` in `repository`, as
    /// `index` names it: a File actions menu built for it acts on nothing
    /// else.
    pub(super) fn shows_file(
        &self,
        repository: &Option<PathBuf>,
        path: &std::path::Path,
        index: usize,
    ) -> bool {
        let shown = if self.mode == WorkspaceMode::Working {
            self.working_selected.map(|(index, _)| index)
        } else {
            self.selected_file
        };
        self.path == *repository
            && self.page == AppPage::Repository
            && shown == Some(index)
            && self
                .selected_file
                .and_then(|index| self.files.get(index))
                .is_some_and(|file| file.path() == path)
    }

    /// What Compare needs below the chrome to show three whole diff lines of
    /// a text comparison: its toolbar's rows in the column it would have
    /// beside the rail and the inspector, the review options' row, the
    /// editor's 8 px padding above and below its text, three lines at the
    /// code size, and the footer. Its text widths are cached as the chrome's
    /// are, so History's frames ask the text system nothing for it either.
    pub(crate) fn compare_minimum(&self, window: &Window, cx: &App) -> Pixels {
        let rem = window.rem_size();
        let options = rem * 0.25 * 2. + rem * 1.5 + px(1.);
        let line = window.pixel_snap(appearance::code_text() * 1.5);
        self.compare_toolbar_minimum(window, cx)
            + options
            + px(8.) * 2.
            + line * 3.
            + window.pixel_snap(appearance::ui_size(COMPARE_FOOTER_HEIGHT))
    }

    /// Compare's toolbar height in the column it would have beside the rail
    /// and the inspector (`compare_toolbar_height`), which
    /// [`Self::compare_minimum`] counts: the path's one row and the text
    /// modes, on that row or the next.
    pub(crate) fn compare_toolbar_minimum(&self, window: &Window, cx: &App) -> Pixels {
        let width = self.repository_width(window, cx);
        let narrow = width < appearance::ui_size(SIDEBAR_FIT_WIDTH);
        let rail = appearance::ui_size(44.);
        let columns = ColumnMinimums::new(width, rail, narrow);
        let column = width - rail - self.expected_inspector_width(width, &columns);
        compare_toolbar_height(column, columns.content - rail, window)
    }
}

/// The text the comparison's pane shows (`GitTurtle::shown_text`).
#[derive(Clone, Copy)]
pub(crate) enum ShownText<'a> {
    /// The patch, the Before or the After text, which the pane rings.
    Editor(&'a Entity<EditorState>),
    /// Split, whose sides ring their own text.
    Split(&'a Entity<split_diff::SplitView>),
}

/// How the comparison path's row lays out (`path_actions`): its actions and
/// the room the path gets beside them on their one line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PathRow {
    pub(super) actions: PathActions,
    pub(super) room: Pixels,
}

impl PathRow {
    /// No file: the placeholder, whole, beside labelled actions.
    pub(super) const WHOLE: Self = Self {
        actions: PathActions::Labelled,
        room: Pixels::MAX,
    };
}

/// Compare's path as it shows in `room` (`path_tail`), in its font, laid
/// out again only when the path, the room, the font or the sizes change.
fn shown_compare_path(path: &SharedString, room: Pixels, window: &Window) -> SharedString {
    let key = LineKey::current(window);
    COMPARE_PATH_TAIL.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((cached, cached_path, cached_room, shown)) = &*cache
            && *cached == key
            && cached_path == path
            && *cached_room == room
        {
            return shown.clone();
        }
        let shown: SharedString = path_tail(path, room, |text| {
            shaped_width(text, appearance::ui_text(12.), FontWeight::MEDIUM, window).ceil()
        })
        .into();
        *cache = Some((key, path.clone(), room, shown.clone()));
        shown
    })
}

/// How the comparison path's row lays out its actions (`path_actions`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PathActions {
    /// Copy path and File history as icons, Blame labelled.
    Labelled,
    /// Every action as its icon.
    Icons,
    /// The actions folded into one File actions menu.
    Menu,
}

/// An action File actions offers for the file at an index.
type FileAction = fn(&mut GitTurtle, usize, &mut Window, &mut Context<GitTurtle>);

/// The selected commit's author as one line of the inspector's metadata:
/// whole, or ending in an ellipsis inside its box ([`ellipsis_end`]) where
/// a narrow inspector or a large interface size leaves less room than the
/// name, rather than cut by its box, as "GitTurtle QA" was at 18 pt. Its
/// tooltip and, as a label's value, its accessible name are the whole name.
pub(super) fn author_line(name: SharedString, text: impl IntoElement) -> Stateful<Div> {
    let tooltip = name.clone();
    ellipsis_end(
        div()
            .id("commit-author")
            .debug_selector(|| "commit-author".into())
            .min_w_0()
            // AccessKit adapters read a label's text from its value.
            .role(Role::Label)
            .aria_label(name.clone())
            .aria_value(name)
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx)),
    )
    .child(text)
}

/// The labelled text-mode group's width for `names`: its `p_0p5` either
/// side, each the shared `button` helper's 10 px of padding either side of
/// its label, `gap_0p5` apart. Laid out again only when the names, the font
/// or the sizes change.
fn text_modes_width(names: &[&str], window: &Window) -> Pixels {
    let rem = window.rem_size();
    let labels = cached_text_width(&TEXT_MODES, &names.join("\n"), window, || {
        line_widths(
            &names
                .iter()
                .map(|name| (*name, appearance::ui_text(12.)))
                .collect::<Vec<_>>(),
            window,
        )
    });
    rem * 0.125 * 2.
        + labels
        + appearance::ui_size(20.) * names.len() as f32
        + rem * 0.125 * names.len().saturating_sub(1) as f32
}

/// Compare's toolbar height in a preview `column` wide whose narrowest is
/// `column_min`: the path's row, held at its 220 px allotment or the whole
/// narrowest column, then the text modes, labelled where they fit a row and
/// otherwise their one-control menu, on that row or the next, between
/// `py_1` and the bottom rule, at least its 42 px.
fn compare_toolbar_height(column: Pixels, column_min: Pixels, window: &Window) -> Pixels {
    const MODES: [&str; 4] = ["Diff", "Split", "Before", "After"];
    let rem = window.rem_size();
    let room = column - rem * 1.5;
    let control = appearance::ui_size(28.);
    let labelled = text_modes_width(&MODES, window);
    let (modes, height) = if labelled <= room {
        (labelled, control + rem * 0.25)
    } else {
        (text_mode_menu_width(window), control)
    };
    let gap = rem * 0.375;
    let rows = if modes_share_the_path_row(modes, column, column_min, window) {
        control.max(height)
    } else {
        control + gap + height
    };
    (rem * 0.25 * 2. + rows + px(1.)).max(appearance::ui_size(42.))
}

/// The space beside the collapsed text modes' label, at the default
/// interface size: an icon's inset, which the menu gives back to the
/// toolbar's padding on a row of its own, so its label starts at the path's
/// left edge while its frame and focus ring keep inside the column.
pub(super) const TEXT_MODE_MENU_INSET: f32 = crate::ICON_INSET;

/// The collapsed text modes' menu at its widest: its inset either side of
/// the widest mode's label, then the shared `button` helper's 6 px gap and
/// the caret.
fn text_mode_menu_width(window: &Window) -> Pixels {
    let widest = cached_width(&TEXT_MODE_WIDEST, &LineKey::current(window), || {
        line_widths(&[("Before", appearance::ui_text(12.))], window)
    });
    appearance::ui_size(TEXT_MODE_MENU_INSET * 2. + 6.) + widest + window.rem_size() * 0.875
}

/// Whether text modes `modes` wide share the path's row in a preview
/// `column` wide whose narrowest is `column_min`: the path held at its
/// 220 px allotment, or the whole narrowest column, then `gap_1p5` and the
/// modes inside the toolbar's `px_3`.
fn modes_share_the_path_row(
    modes: Pixels,
    column: Pixels,
    column_min: Pixels,
    window: &Window,
) -> bool {
    let rem = window.rem_size();
    let path = appearance::ui_size(220.).min((column_min - appearance::ui_size(19.5)).max(px(0.)));
    path + rem * 0.375 + modes <= column - rem * 1.5
}

/// The History inspector's changed-file filter's placeholder, which reads
/// the short "Filter" where it does not fit whole, as the Working filter's
/// does, rather than a word cut at the field's edge ("Filter changed").
pub(crate) const CHANGED_FILTER_PLACEHOLDER: &str = "Filter changed paths…";
/// Its accessible name, whole whatever form the placeholder takes.
pub(crate) const CHANGED_FILTER_NAME: &str = "Filter changed paths";

thread_local! {
    static FILES_COUNT: TextWidth = const { RefCell::new(None) };
    static FILES_LABEL: RefCell<Option<(LineKey, Pixels)>> = const { RefCell::new(None) };
    static TEXT_MODES: TextWidth = const { RefCell::new(None) };
    static FOOTER_LINE: TextWidth = const { RefCell::new(None) };
    static COMPARE_PATH: TextWidth = const { RefCell::new(None) };
    /// The path Compare last showed, for its room (`shown_compare_path`).
    static COMPARE_PATH_TAIL: RefCell<Option<(LineKey, SharedString, Pixels, SharedString)>> =
        const { RefCell::new(None) };
    static PARENT_LABELS: TextWidth = const { RefCell::new(None) };
    static AREA_BADGE: TextWidth = const { RefCell::new(None) };
    static STATUS_WORDS: RefCell<Option<(LineKey, Pixels)>> = const { RefCell::new(None) };
    static BLAME_LABEL: RefCell<Option<(LineKey, Pixels)>> = const { RefCell::new(None) };
    static TEXT_MODE_WIDEST: RefCell<Option<(LineKey, Pixels)>> = const { RefCell::new(None) };
    /// The changed-file filter's placeholder as it fits the width its field
    /// last painted at (`workspace::placeholder_fit`).
    static CHANGED_FILTER_FIT: crate::workspace::PlaceholderFit = const { RefCell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// What Compare's path showed in the last frame drawn and its whole
    /// accessible name (`path_tail`).
    pub(crate) static COMPARE_PATH_SHOWN: RefCell<Option<(SharedString, SharedString)>> =
        const { RefCell::new(None) };
}
