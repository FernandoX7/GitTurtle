//! Transient attribution view state, rendering, and keyboard-reveal layout.

use crate::host::{BlameHost, empty, rescale_list_scroll, short_oid};
use gitturtle_core::{Blame, BlameTarget, Commit, LineHistory};
use gitturtle_theme::text_cut;
use gitturtle_ui::a11y::{self as native_accessibility, static_text, text as static_text_id};
use gitturtle_ui::appearance::{self, CodeFont as _, palette};
use gitturtle_ui::controls::{
    button, button_frame, control_icon, label_text_width, labelled_button_width,
    placed_button_width,
};
use gitturtle_ui::copy_feedback;
use gitturtle_ui::focus_reveal::{FocusReveal, Trigger};
use gitturtle_ui::focus_ring::FocusRing;
use gitturtle_ui::scroll_cue::ScrollCue;
use gitturtle_ui::text_layout::{TextWidth, path_tail, shaped_width};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Copy as InputCopy;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{self, prelude::*, *};
use std::any::Any;
use std::path::{Path, PathBuf};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pending {
    Attribution,
    History(usize),
}

/// What scrolls each of Blame's Tab stops into view, whole, as its focus
/// comes from the keyboard (DESIGN.md: whole focus).
#[derive(Clone)]
pub struct Reveals {
    panel: FocusReveal,
    footer: FocusReveal,
    /// The line history's capped list, where the footer has its full height
    /// and the list scrolls by itself.
    history: FocusReveal,
}

impl Default for Reveals {
    fn default() -> Self {
        let keyboard = || FocusReveal::new(Trigger::Keyboard);
        Self {
            panel: keyboard(),
            footer: keyboard(),
            history: keyboard(),
        }
    }
}

impl Reveals {
    fn focus_removed(&self, compact: bool, footer_full: bool, window: &Window) -> bool {
        let footer_hash = matches!(
            self.footer.focused(window),
            Some(ElementId::NamedInteger(name, _)) if name.as_ref() == "line-history-hash"
        );
        let hash = if footer_full {
            footer_hash
        } else {
            self.history.focused(window).is_some()
        };
        hash || (!compact
            && self.panel.focused(window) == Some(ElementId::from("blame-source-scope")))
    }

    fn track_panel(&self, id: &'static str, button: Button, room: Pixels, cx: &App) -> Button {
        let focus = self.panel.focus(id, cx);
        let panel = self.panel.control(focus.clone(), room);
        gpui_kit::base::ElementExt::on_prepaint(
            button.track_focus(&focus),
            move |bounds, window, cx| panel(vec![bounds], window, cx),
        )
    }

    fn track_list(
        &self,
        id: impl Into<ElementId>,
        button: Button,
        room: Pixels,
        cx: &App,
    ) -> Button {
        let focus = self.history.focus(id, cx);
        let history = self.history.control(focus.clone(), room);
        let footer = self
            .footer
            .control_within(focus.clone(), room, &self.history);
        let panel = self.panel.control_within(focus.clone(), room, &self.footer);
        gpui_kit::base::ElementExt::on_prepaint(
            button.track_focus(&focus),
            move |bounds, window, cx| {
                history(vec![bounds], window, cx);
                footer(vec![bounds], window, cx);
                panel(vec![bounds], window, cx);
            },
        )
    }

    fn track(&self, id: impl Into<ElementId>, button: Button, room: Pixels, cx: &App) -> Button {
        let focus = self.footer.focus(id, cx);
        let footer = self.footer.control(focus.clone(), room);
        let panel = self.panel.control_within(focus.clone(), room, &self.footer);
        gpui_kit::base::ElementExt::on_prepaint(
            button.track_focus(&focus),
            move |bounds, window, cx| {
                footer(vec![bounds], window, cx);
                panel(vec![bounds], window, cx);
            },
        )
    }
}

#[derive(Default)]
pub struct State {
    pub visible: bool,
    pub focus: Option<FocusHandle>,
    /// Whether a compact header's source line shows the lineage note it
    /// gave up beneath it, the press the keyboard reaches it by.
    pub note_open: bool,
    pub reveals: Reveals,
    pub previous: Option<Box<State>>,
    pub repository: Option<PathBuf>,
    pub target: Option<BlameTarget>,
    pub data: Option<Blame>,
    pub history: Option<LineHistory>,
    pub selected: Option<usize>,
    pub pending: Option<Pending>,
    pub error: Option<String>,
    pub task: Option<Task<()>>,
    pub scroll: UniformListScrollHandle,
    pub return_context: Option<Rc<dyn Any>>,
}

impl State {
    pub fn rescale_lists(&self, ratio: f32) {
        rescale_list_scroll(&self.scroll, ratio);
        if let Some(previous) = &self.previous {
            previous.rescale_lists(ratio);
        }
    }

    pub fn pause_for_tab(&mut self) {
        self.task = None;
        if self.pending.take().is_some() {
            self.error = Some("Attribution paused on tab switch; Reload to continue.".into());
        }
        if let Some(previous) = &mut self.previous {
            previous.pause_for_tab();
        }
    }

    pub fn retained_bytes(&self) -> usize {
        self.previous
            .as_ref()
            .map_or(0, |previous| previous.retained_bytes())
            + self.history.as_ref().map_or(0, |history| {
                history.commits.iter().map(Commit::history_bytes).sum()
            })
            + self.data.as_ref().map_or(0, |data| {
                data.lines
                    .iter()
                    .map(|line| {
                        std::mem::size_of_val(line)
                            + line.text.capacity()
                            + line.attribution.as_ref().map_or(0, |attribution| {
                                std::mem::size_of_val(attribution.as_ref())
                                    + attribution.oid.capacity()
                                    + attribution.author.capacity()
                                    + attribution.subject.capacity()
                                    + attribution.path.as_os_str().len()
                            })
                    })
                    .sum()
            })
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// How far the footer's content reaches past its view.
    #[cfg(any(test, feature = "test-support"))]
    pub fn footer_overflow(&self) -> Pixels {
        self.reveals.footer.scroll().max_offset().y
    }

    /// How far the footer is scrolled.
    #[cfg(any(test, feature = "test-support"))]
    pub fn footer_offset(&self) -> Pixels {
        self.reveals.footer.scroll().offset().y
    }

    /// The capped line-history list's reveal.
    #[cfg(any(test, feature = "test-support"))]
    pub fn history_reveal(&self) -> FocusReveal {
        self.reveals.history.clone()
    }

    /// Points the open attribution at `path`, as a working-tree one reads.
    #[cfg(any(test, feature = "test-support"))]
    pub fn name_target(&mut self, path: &str) {
        self.target = Some(BlameTarget::Working { path: path.into() });
    }

    /// Marks the open attribution as read from a shallow repository.
    #[cfg(any(test, feature = "test-support"))]
    pub fn mark_shallow(&mut self) {
        if let Some(data) = self.data.as_mut() {
            data.shallow = true;
        }
    }

    /// How far the whole pane's content reaches past its view.
    #[cfg(any(test, feature = "test-support"))]
    pub fn panel_overflow(&self) -> Pixels {
        self.reveals.panel.scroll().max_offset().y
    }

    /// The footer's reveal.
    #[cfg(any(test, feature = "test-support"))]
    pub fn footer_reveal(&self) -> FocusReveal {
        self.reveals.footer.clone()
    }

    /// The pane's own reveal.
    #[cfg(any(test, feature = "test-support"))]
    pub fn panel_reveal(&self) -> FocusReveal {
        self.reveals.panel.clone()
    }

    /// How many commits the shown line history lists.
    #[cfg(any(test, feature = "test-support"))]
    pub fn history_rows(&self) -> usize {
        self.history
            .as_ref()
            .map_or(0, |history| history.commits.len())
    }

    /// The attribution lines' focus handle, while a target is open.
    #[cfg(any(test, feature = "test-support"))]
    pub fn focus(&self) -> Option<FocusHandle> {
        self.focus.clone()
    }

    /// Whether the shown attribution lines draw `ring`, the window's keyboard
    /// ring, on their edge this frame.
    pub fn ring_shows(&self, ring: &FocusRing) -> bool {
        self.visible && self.focus.as_ref().is_some_and(|focus| ring.shows(focus))
    }

    pub fn owns_focus(&self, window: &Window) -> bool {
        self.visible
            && self
                .focus
                .as_ref()
                .is_some_and(|focus| focus.is_focused(window))
    }

    pub fn hide(&mut self) {
        self.visible = false;
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible && self.target.is_some();
    }

    pub fn depth(&self) -> usize {
        usize::from(self.target.is_some())
            + self
                .previous
                .as_ref()
                .map_or(0, |previous| previous.depth())
    }

    pub fn accepts(&self, repository: &Path, target: &BlameTarget, pending: Pending) -> bool {
        self.repository.as_deref() == Some(repository)
            && self.target.as_ref() == Some(target)
            && self.pending == Some(pending)
    }

    /// The Copy line button's mark: the attributed file, at its revision or
    /// in the working tree, and the selected line.
    pub fn copy_line_mark(&self) -> copy_feedback::Mark {
        let file = self.target.as_ref().map(|target| match target {
            BlameTarget::Committed { oid, path } => (Some(oid), path),
            BlameTarget::Working { path } => (None, path),
        });
        copy_feedback::Mark::new("copy-blame-line", (file, self.selected))
    }

    /// Blame in a pane `pane` big, in the frame it is drawn.
    pub fn render(
        &self,
        pane: Size<Pixels>,
        history_row_height: f32,
        focus_ring: &FocusRing,
        host: Rc<dyn BlameHost>,
        window: &Window,
        cx: &mut App,
    ) -> AnyElement {
        let Some(focus) = &self.focus else {
            return empty(
                "Attribution unavailable",
                "Close this view and reopen attribution.",
            );
        };
        let p = palette(cx);
        let count = self.data.as_ref().map_or(0, |data| data.lines.len());
        let selected = self
            .selected
            .and_then(|index| self.data.as_ref()?.lines.get(index));
        let attribution = selected.and_then(|line| line.attribution.as_ref());
        let path = self
            .target
            .as_ref()
            .map_or(String::new(), |target| target.path().display().to_string());
        let busy = self.pending.is_some();
        let working = matches!(self.target, Some(BlameTarget::Working { .. }));
        let source = if working {
            "Working file · raw snapshot relative to HEAD".into()
        } else {
            self.target
                .as_ref()
                .and_then(|target| match target {
                    BlameTarget::Committed { oid, .. } => {
                        Some(format!("Committed revision {}", short_oid(oid)))
                    }
                    _ => None,
                })
                .unwrap_or_default()
        };
        let lineage = if working {
            "Staged and unstaged edits are uncommitted. Detected renames retain HEAD attribution; copies and moved lines are not traced."
        } else {
            "Follows whole-file renames across merge parents. Copies and moved lines across files are not traced."
        };
        let summary = attribution.map_or_else(
            || {
                if selected.is_some() {
                    "Uncommitted line".into()
                } else {
                    "Select a line to inspect its origin".into()
                }
            },
            |attribution| attribution.subject.clone(),
        );
        let detail = attribution.map_or_else(
            || if selected.is_some() {
                "This line is uncommitted, so Compare commit and History of line are unavailable. Arrow keys select another line; Copy line preserves its exact source text.".into()
            } else {
                "Arrow keys select a line. Copy line preserves its exact source text.".into()
            },
            |attribution| format!(
                "{} · {} · {}:{}",
                attribution.author,
                host.full_date(attribution.timestamp),
                attribution.path.display(),
                selected.map_or(0, |line| line.original_line)
            ),
        );
        let action_reason = if busy {
            Some("unavailable while a read is in progress")
        } else if attribution.is_none() {
            Some(if selected.is_some() {
                "unavailable for an uncommitted line"
            } else {
                "unavailable until a committed line is selected"
            })
        } else {
            None
        };
        let action_label = |name: &str| {
            action_reason.map_or_else(|| name.to_owned(), |reason| format!("{name}, {reason}"))
        };
        let empty_title = if busy {
            "Reading attribution…"
        } else {
            "No source lines"
        };
        let empty_detail =
            "Choose a regular UTF-8 text file. Attribution is limited to 2 MiB and 100,000 lines.";
        let least_lines = px(history_row_height) * 3.;
        let room = appearance::button_ring_room(cx);
        let least_footer = appearance::ui_size(28.) + room * 2. + px(3.);
        let divider = ScrollCue::divider_height(window);
        let header = full_blame_header(&source, pane.width, window)
            + self
                .data
                .as_ref()
                .filter(|data| data.shallow)
                .map_or(Pixels::ZERO, |_| shallow_line_height(pane.width, window));
        let compact = pane.height < header + least_lines + least_footer;
        let footer_compact =
            pane.height < header + least_lines + full_footer_first_action(room, window);
        let limit_note = self.history.as_ref().map(|history| {
            if history.truncated {
                TRUNCATED_LIMIT_NOTE
            } else {
                LIMIT_NOTE
            }
        });
        let footer_full = pane.height >= header + least_lines + appearance::ui_size(FOOTER_FULL)
            && pane.width
                >= one_row_of_actions(
                    attribution.map(|line| short_oid(&line.oid)).as_deref(),
                    window,
                );
        if self.reveals.focus_removed(compact, footer_full, window) {
            let lines = focus.clone();
            window.defer(cx, move |window, cx| lines.focus(window, cx));
        }
        let tracing = matches!(self.pending, Some(Pending::History(_)));
        let line_history_label = if tracing && !footer_full {
            "Tracing…"
        } else {
            "History of line"
        };
        #[cfg(any(test, feature = "test-support"))]
        LINE_HISTORY_LABEL_DRAWN.set(Some(line_history_label));
        let reveals = &self.reveals;
        reveals.history.reveal(window, cx);
        reveals.footer.reveal(window, cx);
        reveals.panel.reveal(window, cx);
        let cue = ScrollCue::revealing(&reveals.panel, Pixels::ZERO);
        let reload_labelled = pane.width >= appearance::ui_size(RELOAD_LABEL_WIDTH);
        let heading_room = {
            let rem = window.rem_size();
            let back = labelled_button_width("Back", &BACK_LABEL, window);
            let reload = if reload_labelled {
                labelled_button_width("Reload", &RELOAD_LABEL, window)
            } else {
                window.pixel_snap(appearance::ui_size(28.))
            };
            let gutter = if cue.kept() {
                ScrollCue::gutter()
            } else {
                Pixels::ZERO
            };
            pane.width - gutter - rem * 0.75 * 2. - back - reload - rem * 0.5 * 2.
        };
        let footer_cue = ScrollCue::revealing(&reveals.footer, room);
        let close_host = Rc::clone(&host);
        let reload_host = Rc::clone(&host);
        let copy_action_host = Rc::clone(&host);
        let compare_host = Rc::clone(&host);
        let line_history_host = Rc::clone(&host);
        let copy_button_host = Rc::clone(&host);
        let row_host = Rc::clone(&host);
        let data_for_rows = self.data.clone();
        let selected_index = self.selected;

        cue.list(
            div()
                .on_children_prepainted(cue.observe(reveals.panel.observe()))
                .id("blame-panel")
                .debug_selector(|| "blame-panel".into())
                .overflow_y_scroll()
                .track_scroll(reveals.panel.scroll())
                .size_full()
                .flex()
                .flex_col()
                .min_w_0()
                .bg(rgb(p.canvas))
                .child(
                    div()
                        .flex_shrink_0()
                        .map(|row| if compact { row.px_3().py_1() } else { row.p_3() })
                        .flex()
                        .items_center()
                        .gap_2()
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .child({
                            let back = button("close-blame", "Back", "arrow-left", false)
                                .accessibility_label("Back from attribution · restore previous view")
                                .on_click(move |_, window, cx| close_host.close_blame(window, cx));
                            reveals.track_panel("close-blame", back, room, cx)
                        })
                        .child({
                            const PREFIX: &str = "Blame · ";
                            let whole = format!("{PREFIX}{path}");
                            let width = |text: &str| {
                                shaped_width(
                                    text,
                                    appearance::ui_text(12.),
                                    FontWeight::SEMIBOLD,
                                    window,
                                )
                                .ceil()
                            };
                            let after_prefix = (heading_room - width(PREFIX)).max(Pixels::ZERO);
                            let fitted = path_tail(&path, after_prefix, width);
                            let shown = if width(&fitted) <= after_prefix {
                                format!("{PREFIX}{fitted}")
                            } else {
                                path_tail(&path, heading_room.max(Pixels::ZERO), width)
                            };
                            #[cfg(any(test, feature = "test-support"))]
                            HEADING_DRAWN.with_borrow_mut(|drawn| *drawn = Some(shown.clone()));
                            let tooltip = whole.clone();
                            static_text(
                                div()
                                    .id("blame-heading")
                                    .debug_selector(|| "blame-heading".into())
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(appearance::ui_text(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .tooltip(move |window, cx| {
                                        Tooltip::new(tooltip.clone()).build(window, cx)
                                    })
                                    .child(shown),
                                whole,
                            )
                        })
                        .child({
                            let reload_label = if reload_labelled { "Reload" } else { "" };
                            let reload_tooltip = if reload_label.is_empty() {
                                RELOAD_TOOLTIP_NAMED
                            } else {
                                RELOAD_TOOLTIP
                            };
                            let reload_name = if busy {
                                "Reload attribution, unavailable while a read is in progress"
                            } else {
                                "Reload attribution"
                            };
                            #[cfg(any(test, feature = "test-support"))]
                            RELOAD_TOOLTIP_DRAWN.set(Some((reload_tooltip, reload_name)));
                            let reload = button("reload-blame", reload_label, "refresh", false)
                                .debug_selector(|| "reload-blame".into())
                                .accessibility_label(reload_name)
                                .disabled(busy)
                                .tooltip(reload_tooltip)
                                .on_click(move |_, window, cx| reload_host.reload_blame(window, cx));
                            reveals.track_panel("reload-blame", reload, room, cx)
                        }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .px_3()
                        .map(|block| if compact { block.py_1() } else { block.py_2() })
                        .flex()
                        .flex_col()
                        .gap_1()
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .map(|block| {
                            if compact {
                                let scope =
                                    self.blame_source_scope(&source, lineage, Rc::clone(&host), window);
                                block.child(reveals.track_panel("blame-source-scope", scope, room, cx))
                            } else {
                                block.child(static_text(
                                    div()
                                        .id("blame-source-scope")
                                        .debug_selector(|| "blame-source-scope".into())
                                        .text_size(appearance::ui_text(11.))
                                        .child(source.clone())
                                        .children(appearance::text_probe(|| {
                                            SOURCE_SCOPE_TEXT.into()
                                        })),
                                    source.clone(),
                                ))
                            }
                        })
                        .when(compact && self.note_open, |block| {
                            block.child(static_text_id("blame-source-note", lineage))
                        })
                        .when(!compact, |block| {
                            block.child(static_text(
                                div()
                                    .id("blame-lineage-limit")
                                    .debug_selector(|| "blame-lineage-limit".into())
                                    .min_w_0()
                                    .truncate()
                                    .text_size(appearance::ui_text(10.))
                                    .text_color(rgb(p.muted))
                                    .tooltip(move |window, cx| {
                                        Tooltip::new(lineage).build(window, cx)
                                    })
                                    .child(lineage),
                                lineage,
                            ))
                        }),
                )
                .children(self.data.as_ref().filter(|data| data.shallow).map(|_| {
                    static_text_id("blame-shallow-boundary", SHALLOW_LINE)
                        .flex_shrink_0()
                        .px_3()
                        .py_2()
                        .text_size(appearance::ui_text(11.))
                        .text_color(rgb(p.warning))
                }))
                .children(self.error.as_ref().map(|error| {
                    static_text_id("blame-error", format!("Attribution unavailable: {error}"))
                        .flex_shrink_0()
                        .max_h(px(100.))
                        .overflow_y_scroll()
                        .p_3()
                        .text_size(appearance::ui_text(11.))
                        .text_color(rgb(p.warning))
                }))
                .child(native_accessibility::clips_children(
                    div()
                        .on_children_prepainted(reveals.panel.control(focus.clone(), room))
                        .id("blame-lines-region")
                        .role(Role::ListBox)
                        .aria_label("Source lines and commit attribution")
                        .tab_stop(true)
                        .key_context("GitTurtleList")
                        .on_action(move |_: &InputCopy, window, cx| {
                            copy_action_host.copy_line(false, window, cx);
                        })
                        .track_focus(focus)
                        .flex_1()
                        .min_h(least_lines)
                        .min_w_0()
                        .relative()
                        .debug_selector(|| "blame-lines-region".into())
                        .child(if count == 0 {
                            div()
                                .id("blame-empty-state")
                                .size_full()
                                .child(empty(empty_title, empty_detail))
                                .into_any_element()
                        } else {
                            uniform_list("blame-lines", count, move |range: std::ops::Range<usize>, _, cx| {
                                let Some(data) = data_for_rows.as_ref() else {
                                    return Vec::new();
                                };
                                range
                                    .map(|index| {
                                        render_blame_row(
                                            data,
                                            index,
                                            selected_index == Some(index),
                                            history_row_height,
                                            Rc::clone(&row_host),
                                            cx,
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .size_full()
                            .track_scroll(&self.scroll)
                            .into_any_element()
                        })
                        .children(focus_ring.edge(focus, rgb(p.accent))),
                ))
                .child(
                    ScrollCue::divider(rgb(p.border)).when(cue.kept(), |line| line.mr(-room)),
                )
                .child(
                    footer_cue
                        .list(
                            div()
                                .on_children_prepainted(footer_cue.observe(reveals.footer.observe()))
                                .id("blame-footer")
                                .debug_selector(|| "blame-footer".into())
                                .min_h_0()
                                .overflow_y_scroll()
                                .track_scroll(reveals.footer.scroll())
                                .map(|footer| if footer_compact { footer.px_3().py_1() } else { footer.p_3() })
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child({
                                    let line =
                                        static_text_id("blame-selected-summary", summary.clone())
                                            .flex_shrink_0()
                                            .text_size(appearance::ui_text(12.))
                                            .font_weight(FontWeight::MEDIUM);
                                    if footer_compact {
                                        let whole = format!("{summary}\n{detail}");
                                        line.min_w_0()
                                            .truncate()
                                            .aria_label(format!("{summary}. {detail}"))
                                            .tooltip(move |window, cx| {
                                                Tooltip::new(whole.clone()).build(window, cx)
                                            })
                                            .into_any_element()
                                    } else {
                                        let whole = summary;
                                        line.line_clamp(FOOTER_TEXT_LINES)
                                            .text_ellipsis()
                                            .tooltip(move |window, cx| {
                                                Tooltip::new(whole.clone()).build(window, cx)
                                            })
                                            .into_any_element()
                                    }
                                })
                                .when(!footer_compact, |footer| {
                                    let whole = detail.clone();
                                    footer.child(
                                        static_text_id("blame-selected-details", detail)
                                            .flex_shrink_0()
                                            .line_clamp(FOOTER_TEXT_LINES)
                                            .text_ellipsis()
                                            .text_size(appearance::ui_text(10.))
                                            .text_color(rgb(p.muted))
                                            .tooltip(move |window, cx| {
                                                Tooltip::new(whole.clone()).build(window, cx)
                                            }),
                                    )
                                })
                                .child(
                                    div()
                                        .flex()
                                        .flex_shrink_0()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_2()
                                        .child({
                                            let compare = button(
                                                "blame-compare-commit",
                                                "Compare commit",
                                                "",
                                                false,
                                            )
                                            .max_w_full()
                                            .flex_shrink(1.)
                                            .debug_selector(|| "blame-compare-commit".into())
                                            .accessibility_label(action_label("Compare commit"))
                                            .disabled(attribution.is_none() || busy)
                                            .tooltip("Open the line's originating commit; Back restores this attribution and selected line")
                                            .on_click(move |_, window, cx| compare_host.open_commit(window, cx));
                                            reveals.track("blame-compare-commit", compare, room, cx)
                                        })
                                        .child({
                                            let label_cell = |text: &'static str| {
                                                div()
                                                    .row_start(1)
                                                    .col_start(1)
                                                    .min_w_0()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .line_height(relative(1.))
                                                    .when(text != line_history_label, |cell| cell.invisible())
                                                    .child(text)
                                            };
                                            let line_history = button_frame(
                                                "blame-line-history",
                                                line_history_label,
                                                "clock",
                                                false,
                                            )
                                            .icon(control_icon("clock"))
                                            .max_w_full()
                                            .flex_shrink(1.)
                                            .child(
                                                div()
                                                    .debug_selector(|| "blame-line-history-label".into())
                                                    .grid()
                                                    .grid_cols(1)
                                                    .flex_grow(1.)
                                                    .min_w_0()
                                                    .child(label_cell("History of line"))
                                                    .child(label_cell("Tracing…")),
                                            )
                                            .debug_selector(|| "blame-line-history".into())
                                            .accessibility_label(action_label("History of line"))
                                            .disabled(attribution.is_none() || busy)
                                            .on_click(move |_, window, cx| {
                                                line_history_host.load_line_history(window, cx);
                                            });
                                            reveals.track("blame-line-history", line_history, room, cx)
                                        })
                                        .child({
                                            let copy = copy_feedback::copy_button(
                                                self.copy_line_mark(),
                                                "Copy line",
                                                "",
                                                cx,
                                            )
                                            .max_w_full()
                                            .flex_shrink(1.)
                                            .debug_selector(|| "blame-copy-line".into())
                                            .accessibility_label(if selected.is_some() {
                                                "Copy line"
                                            } else {
                                                "Copy line, unavailable until a line is selected"
                                            })
                                            .disabled(selected.is_none())
                                            .on_click(move |_, window, cx| {
                                                copy_button_host.copy_line(true, window, cx);
                                            });
                                            reveals.track("blame-copy-line", copy, room, cx)
                                        })
                                        .children(attribution.map(|attribution| {
                                            let hash = commit_hash_button(
                                                copy_feedback::Mark::new(
                                                    "copy-blame-commit",
                                                    &attribution.oid,
                                                ),
                                                &attribution.oid,
                                                ORIGINATING_HASH,
                                                cx,
                                            )
                                            .max_w_full()
                                            .flex_shrink(1.);
                                            reveals.track("blame-copy-commit", hash, room, cx)
                                        })),
                                )
                                .children((tracing && footer_full).then(|| {
                                    static_text_id("blame-line-history-loading", "Tracing the selected line…")
                                        .flex_shrink_0()
                                        .text_size(appearance::ui_text(11.))
                                }))
                                .children(self.history.as_ref().map(|history| {
                                    div()
                                        .flex()
                                        .flex_col()
                                        .map(|rows| {
                                            if footer_full {
                                                rows.min_h_0()
                                            } else {
                                                rows.flex_shrink_0()
                                            }
                                        })
                                        .gap_1()
                                        .child(
                                            static_text_id(
                                                "blame-line-history-limit",
                                                limit_note.unwrap_or_default(),
                                            )
                                            .flex_shrink_0()
                                            .text_size(appearance::ui_text(10.))
                                            .text_color(rgb(p.muted)),
                                        )
                                        .child(native_accessibility::clips_children(
                                            div()
                                                .when(footer_full, |list| {
                                                    list.on_children_prepainted(reveals.history.observe())
                                                })
                                                .id("line-history-results")
                                                .debug_selector(|| "line-history-results".into())
                                                .flex()
                                                .flex_col()
                                                .map(|list| {
                                                    if footer_full {
                                                        list.min_h_0()
                                                    } else {
                                                        list.flex_shrink_0()
                                                    }
                                                })
                                                .when(footer_full, |list| {
                                                    list.max_h(appearance::ui_size(LIST_CAP))
                                                        .overflow_y_scroll()
                                                        .track_scroll(reveals.history.scroll())
                                                })
                                                .children(history.commits.iter().enumerate().map(
                                                    |(index, commit)| {
                                                        let hash = commit_hash_button(
                                                            copy_feedback::Mark::new(
                                                                ("copy-line-history-commit", index),
                                                                &commit.oid,
                                                            ),
                                                            &commit.oid,
                                                            LINE_HISTORY_HASH,
                                                            cx,
                                                        );
                                                        div()
                                                            .py_1()
                                                            .flex()
                                                            .items_center()
                                                            .gap_2()
                                                            .child(if footer_full {
                                                                reveals.track_list(
                                                                    ("line-history-hash", index),
                                                                    hash,
                                                                    room,
                                                                    cx,
                                                                )
                                                            } else {
                                                                reveals.track(
                                                                    ("line-history-hash", index),
                                                                    hash,
                                                                    room,
                                                                    cx,
                                                                )
                                                            })
                                                            .child(
                                                                static_text_id(
                                                                    ("blame-line-history-subject", index),
                                                                    commit.subject.clone(),
                                                                )
                                                                .flex_1()
                                                                .truncate()
                                                                .text_size(appearance::ui_text(11.)),
                                                            )
                                                            .child(
                                                                static_text_id(
                                                                    ("blame-line-history-author", index),
                                                                    commit.author.clone(),
                                                                )
                                                                .text_size(appearance::ui_text(10.))
                                                                .text_color(rgb(p.muted)),
                                                            )
                                                    },
                                                )),
                                        ))
                                })),
                            "blame-footer-scrollbar",
                        )
                        .flex_shrink(1.)
                        .min_h(least_footer - divider)
                        .max_h(appearance::ui_size(FOOTER_FULL) - divider)
                        .when(cue.kept(), |footer| footer.mr(-room)),
                ),
            "blame-panel-scrollbar",
        )
        .size_full()
        .min_w_0()
        .into_any_element()
    }

    /// The compact header's source line, the note its form gave up (`lineage`)
    /// in its name and tooltip, and a press, the keyboard's way to it, showing
    /// it beneath.
    pub fn blame_source_scope(
        &self,
        source: &str,
        lineage: &str,
        host: Rc<dyn BlameHost>,
        window: &Window,
    ) -> Button {
        let pull = window.pixel_snap(window.rem_size() * 0.25);
        let tooltip = SharedString::from(format!("{source}\n{lineage}"));
        let name = SharedString::from(if self.note_open {
            format!("{source}. Hide the lineage note")
        } else {
            format!("{source}. Show the lineage note: {lineage}")
        });
        #[cfg(any(test, feature = "test-support"))]
        {
            SOURCE_SCOPE_TOOLTIP.with_borrow_mut(|drawn| *drawn = Some(tooltip.clone()));
            SOURCE_SCOPE_NAME.with_borrow_mut(|drawn| *drawn = Some(name.clone()));
        }
        Button::new("blame-source-scope")
            .debug_selector(|| "blame-source-scope".into())
            .ghost()
            .xsmall()
            .compact()
            .self_start()
            .max_w_full()
            .ml(-pull)
            .text_size(appearance::ui_text(11.))
            .child(
                div()
                    .debug_selector(|| SOURCE_SCOPE_TEXT.into())
                    .min_w_0()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .line_height(relative(1.))
                    .child(source.to_owned())
                    .children(appearance::text_probe(|| SOURCE_SCOPE_TEXT.into())),
            )
            .accessibility_label(name)
            .aria_expanded(self.note_open)
            .tooltip(tooltip)
            .on_click(move |_, _, cx| {
                host.toggle_note(cx);
            })
    }
}

fn render_blame_row(
    data: &Blame,
    index: usize,
    selected: bool,
    history_row_height: f32,
    host: Rc<dyn BlameHost>,
    cx: &App,
) -> AnyElement {
    let Some(line) = data.lines.get(index) else {
        return div().into_any_element();
    };
    let digits = data.lines.len().max(1).ilog10() as usize + 1;
    let line_no_width = appearance::ui_size((digits.max(3) as f32 * 7.5 + 16.).clamp(40., 76.));
    let attribution_width = appearance::ui_size(180.).clamp(px(120.), px(260.));
    let p = palette(cx);
    let label = line.attribution.as_ref().map_or_else(
        || "Uncommitted".into(),
        |a| format!("{} · {}", short_oid(&a.oid), a.author),
    );
    let source = line.text.trim_end_matches(['\r', '\n']);
    let full = display_excerpt(source, 1024);
    let tooltip = if full != source {
        format!("{full}\nLong line shortened for display. Copy line preserves the complete source.")
    } else {
        full.clone()
    };
    div()
        .id(("blame-line", index))
        .role(Role::ListBoxOption)
        .aria_selected(selected)
        .when(selected, |row| row.aria_active_descendant())
        .aria_label(format!("Line {} · {} · {}", index + 1, label, full))
        .h(px(history_row_height))
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .border_l_2()
        .border_color(rgb(if selected { p.accent } else { p.canvas }))
        .bg(rgb(if selected { p.selected } else { p.canvas }))
        .hover(|style| style.bg(rgb(p.row_hover(selected))))
        .cursor_pointer()
        .child(
            div()
                .w(line_no_width)
                .flex_shrink_0()
                .text_right()
                .text_size(appearance::ui_text(10.))
                .text_color(rgb(p.muted))
                .child((index + 1).to_string()),
        )
        .child(
            div()
                .w(attribution_width)
                .flex_shrink_0()
                .truncate()
                .text_size(appearance::ui_text(10.))
                .text_color(rgb(if line.attribution.is_some() {
                    p.muted
                } else {
                    p.modified
                }))
                .child(label),
        )
        .child(
            blame_source(index, cx)
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                .child(full),
        )
        .on_click(move |_, window, cx| host.select_line(index, window, cx))
        .into_any_element()
}

fn full_blame_header(source: &str, pane: Pixels, window: &Window) -> Pixels {
    use appearance::{ui_size, ui_text};
    let rem = window.rem_size();
    let line = |size: f32| (ui_text(size) * 1.618).ceil();
    let weight = window.text_style().font_weight;
    let source_lines = wrapped_lines(source, ui_text(11.), weight, pane - rem * 1.5, window);
    let row = ui_size(28.) + rem * 0.75 * 2. + px(1.);
    let block = rem * 0.5 * 2. + line(11.) * source_lines as f32 + rem * 0.25 + line(10.) + px(1.);
    row + block
}

const SHALLOW_LINE: &str =
    "Shallow repository · attribution and line history stop at the locally available boundary.";

fn shallow_line_height(pane: Pixels, window: &Window) -> Pixels {
    use appearance::ui_text;
    let rem = window.rem_size();
    let weight = window.text_style().font_weight;
    let lines = wrapped_lines(SHALLOW_LINE, ui_text(11.), weight, pane - rem * 1.5, window);
    rem + (ui_text(11.) * 1.618).ceil() * lines as f32
}

const FOOTER_TEXT_LINES: usize = 2;

fn full_footer_first_action(room: Pixels, window: &Window) -> Pixels {
    use appearance::{ui_size, ui_text};
    let rem = window.rem_size();
    let lines = |size: f32| (ui_text(size) * 1.618).ceil() * FOOTER_TEXT_LINES as f32;
    px(1.) + rem * 0.75 + lines(12.) + rem * 0.5 + lines(10.) + rem * 0.5 + ui_size(28.) + room
}

const LIMIT_NOTE: &str =
    "Line changes · first-parent lineage; copies and other merge parents are excluded.";
const TRUNCATED_LIMIT_NOTE: &str = "Latest 100 line changes · limit reached. First-parent lineage; copies and other merge parents are excluded.";

fn wrapped_lines(
    text: &str,
    size: Pixels,
    weight: FontWeight,
    room: Pixels,
    window: &Window,
) -> usize {
    let mut style = window.text_style();
    style.font_weight = weight;
    window
        .text_system()
        .shape_text(
            SharedString::from(text.to_owned()),
            size,
            &[style.to_run(text.len())],
            Some(room.max(px(1.))),
            None,
        )
        .map_or(1, |lines| {
            lines
                .iter()
                .map(|line| 1 + line.wrap_boundaries().len())
                .sum::<usize>()
                .max(1)
        })
}

fn blame_source(index: usize, cx: &App) -> Stateful<Div> {
    div()
        .id(("blame-source", index))
        .flex_1()
        .min_w_0()
        .truncate()
        .code_font(cx)
        .text_size(appearance::ui_text(11.))
}

fn display_excerpt(source: &str, limit: usize) -> String {
    match text_cut::within_characters(source, limit) {
        Some(end) => format!("{}…", &source[..end]),
        None => source.to_owned(),
    }
}

const FOOTER_FULL: f32 = 260.;
const LIST_CAP: f32 = 130.;

thread_local! {
    static HISTORY_OF_LINE: TextWidth = const { std::cell::RefCell::new(None) };
    static COMPARE_COMMIT: TextWidth = const { std::cell::RefCell::new(None) };
    static COPY_LINE: TextWidth = const { std::cell::RefCell::new(None) };
    static COPIED: TextWidth = const { std::cell::RefCell::new(None) };
    static SHORT_HASH: TextWidth = const { std::cell::RefCell::new(None) };
}

fn one_row_of_actions(hash: Option<&str>, window: &Window) -> Pixels {
    let compare = placed_button_width(
        label_text_width("Compare commit", &COMPARE_COMMIT, window),
        false,
        window,
    );
    let history = labelled_button_width("History of line", &HISTORY_OF_LINE, window);
    let copy = labelled_button_width("Copy line", &COPY_LINE, window);
    let hash = hash.map(|hash| {
        labelled_button_width(hash, &SHORT_HASH, window)
            .max(labelled_button_width("Copied", &COPIED, window))
    });
    let controls = 3. + f32::from(hash.is_some() as u8);
    let rem = window.rem_size();
    window.pixel_snap(rem * 0.75) * 2.
        + compare
        + history
        + copy
        + hash.unwrap_or(Pixels::ZERO)
        + rem * 0.5 * (controls - 1.)
}

const SOURCE_SCOPE_TEXT: &str = "blame-source-scope-text";
const RELOAD_LABEL_WIDTH: f32 = 260.;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static LINE_HISTORY_LABEL_DRAWN: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

/// The label History of line was drawn with last.
#[cfg(any(test, feature = "test-support"))]
pub fn line_history_label_drawn() -> Option<&'static str> {
    LINE_HISTORY_LABEL_DRAWN.get()
}

thread_local! {
    static BACK_LABEL: TextWidth = const { std::cell::RefCell::new(None) };
    static RELOAD_LABEL: TextWidth = const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static HEADING_DRAWN: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// The heading Blame drew last.
#[cfg(any(test, feature = "test-support"))]
pub fn heading_drawn() -> Option<String> {
    HEADING_DRAWN.with_borrow(Clone::clone)
}

const RELOAD_TOOLTIP: &str = "Read a fresh snapshot of this file";
const RELOAD_TOOLTIP_NAMED: &str = "Reload · Read a fresh snapshot of this file";

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static RELOAD_TOOLTIP_DRAWN: std::cell::Cell<Option<(&'static str, &'static str)>> = const { std::cell::Cell::new(None) };
    static SOURCE_SCOPE_NAME: std::cell::RefCell<Option<SharedString>> = const { std::cell::RefCell::new(None) };
    static SOURCE_SCOPE_TOOLTIP: std::cell::RefCell<Option<SharedString>> = const { std::cell::RefCell::new(None) };
}

/// The tooltip the compact source line was drawn with last.
#[cfg(any(test, feature = "test-support"))]
pub fn source_scope_tooltip() -> Option<SharedString> {
    SOURCE_SCOPE_TOOLTIP.with_borrow(Clone::clone)
}

/// The name the compact source line was drawn with last.
#[cfg(any(test, feature = "test-support"))]
pub fn source_scope_name() -> Option<SharedString> {
    SOURCE_SCOPE_NAME.with_borrow(Clone::clone)
}

/// The tooltip and accessible name Reload was drawn with last.
#[cfg(any(test, feature = "test-support"))]
pub fn reload_tooltip_drawn() -> Option<(&'static str, &'static str)> {
    RELOAD_TOOLTIP_DRAWN.get()
}

const ORIGINATING_HASH: (&str, &str) = (
    "Copy originating commit hash",
    "Copy originating commit hash",
);
const LINE_HISTORY_HASH: (&str, &str) = (
    "Copy line-history commit hash",
    "Copy this line-history commit hash",
);

fn commit_hash_button(
    mark: copy_feedback::Mark,
    oid: &str,
    text: (&'static str, &'static str),
    cx: &App,
) -> Button {
    let (name, tooltip) = text;
    let (copy_mark, oid) = (mark.clone(), oid.to_owned());
    copy_feedback::copy_hash_button(mark, short_oid(&oid), tooltip, cx)
        .accessibility_label(name)
        .on_click(move |_, window, cx| {
            copy_feedback::copy(
                window,
                cx,
                Some(copy_mark.clone()),
                "commit hash",
                oid.clone(),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::{Pending, State};
    use gitturtle_core::BlameTarget;
    use gitturtle_preview_ui::test_support::{init_window, shaped_code_font};
    use gitturtle_theme::text_cut::test_support::{CLUSTERS, assert_whole_prefix};
    use gpui_kit::{
        Context, Element as _, IntoElement as _, ParentElement as _, Styled as _, Window, canvas,
    };
    use std::{cell::RefCell, path::Path, rc::Rc};

    fn view_node<
        F: FnOnce(&mut Window, &mut gpui_kit::App) -> gpui_kit::accesskit::Node + 'static,
    >(
        cx: &mut gpui_kit::VisualTestContext,
        build: F,
    ) -> gpui_kit::accesskit::Node {
        struct Probe<F>(Option<F>, Rc<RefCell<Option<gpui_kit::accesskit::Node>>>);
        impl<F: FnOnce(&mut Window, &mut gpui_kit::App) -> gpui_kit::accesskit::Node + 'static>
            gpui_kit::Render for Probe<F>
        {
            fn render(
                &mut self,
                _: &mut Window,
                _: &mut Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                let build = self.0.take();
                let out = self.1.clone();
                canvas(
                    move |_, window, cx| {
                        if let Some(build) = build {
                            *out.borrow_mut() = Some(build(window, cx));
                        }
                    },
                    |_, _, _, _| {},
                )
                .size_full()
            }
        }
        let out = Rc::new(RefCell::new(None));
        let (_, probe) = cx.add_window_view({
            let out = out.clone();
            move |_, _| Probe(Some(build), out)
        });
        probe.update(|window, cx| window.draw(cx).clear(cx));
        out.borrow_mut().take().expect("node built during paint")
    }

    /// A long line's excerpt ends between whole grapheme clusters: a letter
    /// with its combining marks, a ZWJ emoji sequence or a flag at the cut is
    /// left out whole rather than split, the excerpt still within its count.
    #[test]
    fn a_long_lines_excerpt_keeps_whole_grapheme_clusters() {
        for (case, cluster) in CLUSTERS {
            let source = format!("{}{cluster}tail", "a".repeat(9));
            let excerpt = super::display_excerpt(&source, 10);
            let kept = excerpt.strip_suffix('…').expect("an excerpt");
            assert_whole_prefix(&source, kept, case);
            assert_eq!(kept, "a".repeat(9), "{case}");
        }
    }

    /// Blame's two commit hash buttons draw the short ID and are named by what they copy, as
    /// the inspector's Hash is: they were named by the short ID alone.
    #[gpui_kit::test]
    fn commit_hash_buttons_are_named_by_their_action(cx: &mut gpui_kit::TestAppContext) {
        let (_app, cx) = init_window(cx);
        let oid = "0123456789abcdef0123456789abcdef01234567";
        for (text, name) in [
            (super::ORIGINATING_HASH, "Copy originating commit hash"),
            (super::LINE_HISTORY_HASH, "Copy line-history commit hash"),
        ] {
            let node = view_node(cx, move |window, cx| {
                let mark = gitturtle_ui::copy_feedback::Mark::new("copy-blame-commit", oid);
                let button = super::commit_hash_button(mark, oid, text, cx).base(window, cx);
                let element = gpui_kit::RenderOnce::render(button, window, cx).into_element();
                let mut node = gpui_kit::accesskit::Node::new(element.a11y_role().expect("a role"));
                element.write_a11y_info(&mut node);
                node
            });
            assert_eq!(node.label(), Some(name), "{text:?}");
        }
    }

    #[gpui_kit::test]
    fn blame_source_uses_the_code_font(cx: &mut gpui_kit::TestAppContext) {
        let font = shaped_code_font(cx, |probe, cx| {
            super::blame_source(0, cx).child(probe).into_any_element()
        });
        assert_eq!(font.family, "Desktop Mono");
        assert_eq!(font.features.is_calt_enabled(), Some(false));
        assert!(font.features.tag_value_list().contains(&("liga".into(), 0)));
    }

    #[test]
    fn scaling_preserves_active_and_nested_attribution_rows() {
        use gpui_kit::{point, px};
        let state = State {
            selected: Some(50),
            previous: Some(Box::new(State {
                selected: Some(75),
                ..Default::default()
            })),
            ..Default::default()
        };
        state
            .scroll
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(-3400.)));
        let previous = state.previous.as_ref().unwrap();
        previous
            .scroll
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(-6800.)));
        state.rescale_lists(42. / 34.);
        assert_eq!(state.scroll.0.borrow().base_handle.offset().y, px(-4200.));
        assert_eq!(
            previous.scroll.0.borrow().base_handle.offset().y,
            px(-8400.)
        );
        assert_eq!(state.selected, Some(50));
        assert_eq!(previous.selected, Some(75));
    }

    #[test]
    fn stale_target_repository_and_line_history_selection_are_rejected() {
        let target = BlameTarget::Working {
            path: "source".into(),
        };
        let state = State {
            repository: Some("/fixture".into()),
            target: Some(target.clone()),
            pending: Some(Pending::History(3)),
            ..Default::default()
        };
        assert!(state.accepts(Path::new("/fixture"), &target, Pending::History(3)));
        assert!(!state.accepts(Path::new("/other"), &target, Pending::History(3)));
        assert!(!state.accepts(Path::new("/fixture"), &target, Pending::History(4)));
        assert!(!state.accepts(
            Path::new("/fixture"),
            &BlameTarget::Working {
                path: "different".into()
            },
            Pending::History(3)
        ));
    }
}
