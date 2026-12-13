use super::*;
use std::cell::RefCell;

mod tests {
    use super::{
        Availability, BUSY_REASON, COMMANDS, CommandId, NOT_READ_REASON, PaletteContext,
        READING_WORKING_TREE, REFRESHING_ROWS_REASON, Selection, UNAVAILABLE_REASON, matches,
    };
    use gitturtle_ui::BUSY_REASON as UI_BUSY_REASON;
    use std::path::PathBuf;

    #[test]
    fn search_finds_synonyms_and_respects_all_terms_and_bounds() {
        for (query, expected) in [
            ("personal", CommandId::Profiles),
            ("squash", CommandId::Rebase),
            ("blame", CommandId::Blame),
            ("light dark", CommandId::Appearance),
            ("lost commit", CommandId::Reflog),
            ("stash", CommandId::Stashes),
            ("shelve", CommandId::Stashes),
        ] {
            assert!(
                matches(query)
                    .iter()
                    .any(|index| COMMANDS[*index].id == expected)
            );
        }
        assert!(matches("profiles totallyunrelatedterm").is_empty());
        assert!(matches(&"a".repeat(4097)).is_empty());
        assert_eq!(matches("").len(), COMMANDS.len());
    }

    #[test]
    fn availability_distinguishes_hub_busy_selection_and_recovery_states() {
        let _ = BUSY_REASON;
        let mut context = Availability::default();
        assert!(CommandId::Profiles.reason(&context).is_none());
        assert!(CommandId::QuickOpen.reason(&context).is_some());
        assert_eq!(
            CommandId::Stashes.reason(&context),
            Some("Open a repository first")
        );
        context.repository = true;
        assert!(CommandId::History.reason(&context).is_none());
        assert!(CommandId::QuickOpen.reason(&context).is_some());
        assert_eq!(
            CommandId::Stashes.reason(&context),
            Some("Return to the repository workspace first")
        );
        context.workspace = true;
        assert!(CommandId::QuickOpen.reason(&context).is_none());
        assert_eq!(CommandId::Stashes.reason(&context), None);
        context.unsettled = true;
        assert_eq!(
            CommandId::Stashes.reason(&context),
            Some(REFRESHING_ROWS_REASON)
        );
        assert!(CommandId::QuickOpen.reason(&context).is_none());
        context.unsettled = false;
        assert!(CommandId::Blame.reason(&context).is_some());
        context.working_file = true;
        assert!(CommandId::Blame.reason(&context).is_none());
        context.integration = true;
        assert!(CommandId::Rebase.reason(&context).is_some());
        context.busy = Some(UI_BUSY_REASON);
        assert!(CommandId::Profiles.reason(&context).is_some());
        assert_eq!(CommandId::Stashes.reason(&context), Some(UI_BUSY_REASON));
        assert!(CommandId::Activity.reason(&context).is_none());
        for page in [
            CommandId::History,
            CommandId::Changes,
            CommandId::Settings,
            CommandId::Appearance,
        ] {
            assert_eq!(page.reason(&context), None, "{page:?} during a write");
        }
        assert_eq!(CommandId::Projects.reason(&context), Some(UI_BUSY_REASON));
    }

    #[test]
    fn entries_are_offered_only_where_they_can_act() {
        let mut context = Availability {
            repository: true,
            workspace: true,
            ..Availability::default()
        };
        assert_eq!(CommandId::Rebase.reason(&context), None, "at rest");
        context.reading = true;
        assert_eq!(
            CommandId::Rebase.reason(&context),
            Some(READING_WORKING_TREE),
            "while the status is read"
        );
        context.reading = false;
        context.not_read = true;
        assert_eq!(
            CommandId::Rebase.reason(&context),
            Some(NOT_READ_REASON),
            "with none read and none being read"
        );
        context.unavailable = true;
        assert_eq!(
            CommandId::Rebase.reason(&context),
            Some(UNAVAILABLE_REASON),
            "the mark's words first"
        );
        assert_eq!(
            CommandId::Profiles.reason(&context),
            Some(UNAVAILABLE_REASON),
            "Manage Git profiles… on a marked tab"
        );
        assert_eq!(
            CommandId::RecoveryDrafts.reason(&context),
            None,
            "the recovery drafts on a marked tab"
        );
    }

    #[test]
    fn selection_is_bounded_and_enter_or_cancel_can_only_claim_once() {
        let mut selection = Selection::default();
        selection.move_by(-1, 0);
        assert_eq!(selection.index, 0);
        selection.move_by(10, 3);
        assert_eq!(selection.index, 2);
        assert!(!selection.claim(false));
        assert!(selection.claim(true));
        assert!(!selection.claim(true));
    }

    #[test]
    fn refreshed_snapshot_disables_changed_repository_and_hidden_or_busy_workspace() {
        let original = Some(PathBuf::from("/fixture/original"));
        let mut snapshot = PaletteContext {
            availability: Availability {
                repository: true,
                workspace: true,
                ..Availability::default()
            },
            path: original.clone(),
            label: "Original repository".into(),
        };
        assert!(snapshot.allows(&original, CommandId::QuickOpen));
        snapshot.path = Some(PathBuf::from("/fixture/replacement"));
        assert!(!snapshot.allows(&original, CommandId::QuickOpen));
        assert!(!snapshot.allows(&original, CommandId::Profiles));
        snapshot.path = original.clone();
        snapshot.availability.workspace = false;
        assert!(!snapshot.allows(&original, CommandId::QuickOpen));
        assert!(snapshot.allows(&original, CommandId::History));
        snapshot.availability.workspace = true;
        snapshot.availability.busy = Some(UI_BUSY_REASON);
        assert!(!snapshot.allows(&original, CommandId::QuickOpen));
        assert!(snapshot.allows(&original, CommandId::Activity));
    }
}

use gitturtle_ui::BUSY_REASON;

mod render_tests {
    use super::*;
    use core::prelude::v1::test;
    use gitturtle_ui::{
        a11y::written,
        appearance::{self, PaletteExt as _, ThemeChoice, ThemeChoiceExt as _},
        laid_out_text_width, shaped_width,
        test_support::{draw, painted_edges},
    };
    use gpui_kit::component::Root;

    struct TestPaletteHost {
        dialog_hints: shortcuts::DialogHints,
        availability: Availability,
        path: Option<PathBuf>,
        file_scope: FileScope,
        label: String,
    }

    impl Default for TestPaletteHost {
        fn default() -> Self {
            Self {
                dialog_hints: shortcuts::DialogHints::default(),
                availability: Availability::default(),
                path: None,
                file_scope: FileScope::default(),
                label: "Application · no repository open".into(),
            }
        }
    }

    impl Render for TestPaletteHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    struct HostHandle(WeakEntity<TestPaletteHost>);

    impl CommandPaletteHost for HostHandle {
        fn path(&self, cx: &App) -> Option<PathBuf> {
            self.0.upgrade().and_then(|host| host.read(cx).path.clone())
        }

        fn file_scope(&self, cx: &App) -> FileScope {
            self.0
                .upgrade()
                .map(|host| host.read(cx).file_scope.clone())
                .unwrap_or_default()
        }

        fn availability(&self, _: &Window, cx: &App) -> Availability {
            self.0
                .upgrade()
                .map(|host| host.read(cx).availability.clone())
                .unwrap_or_default()
        }

        fn context(&self, window: &Window, cx: &App) -> PaletteContext {
            PaletteContext {
                availability: self.availability(window, cx),
                path: self.path(cx),
                label: self
                    .0
                    .upgrade()
                    .map(|host| host.read(cx).label.clone())
                    .unwrap_or_default(),
            }
        }

        fn observe_changes(
            &self,
            window: &mut Window,
            cx: &mut Context<Palette>,
            on_change: PaletteObserver,
        ) -> Option<Subscription> {
            self.0.upgrade().map(|host| {
                cx.observe_in(&host, window, move |this, _, window, cx| {
                    on_change(this, window, cx);
                })
            })
        }

        fn run_command(&self, _: CommandId, _: &mut Window, _: &mut App) {}
    }

    fn init_ui(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            shortcuts::bind_keys(cx);
            cx.set_reduce_motion(true);
        });
    }

    fn open_host_palette(host: &Entity<TestPaletteHost>, window: &mut Window, cx: &mut App) {
        let handle = Rc::new(HostHandle(host.downgrade()));
        host.update(cx, |host, cx| {
            let path = host.path.clone();
            let file_scope = host.file_scope.clone();
            let context = PaletteContext {
                availability: host.availability.clone(),
                path: path.clone(),
                label: host.label.clone(),
            };
            open_command_palette(
                handle,
                path,
                file_scope,
                context,
                &mut host.dialog_hints,
                window,
                cx,
            );
        });
    }

    fn open_host_shortcuts(host: &Entity<TestPaletteHost>, window: &mut Window, cx: &mut App) {
        host.update(cx, |host, cx| {
            shortcuts::open_help(&mut host.dialog_hints, window, cx);
        });
    }

    fn hub(cx: &mut TestAppContext) -> (Entity<TestPaletteHost>, &mut VisualTestContext) {
        cx.executor().allow_parking();
        init_ui(cx);
        let captured: Rc<RefCell<Option<Entity<TestPaletteHost>>>> = Default::default();
        let observed = captured.clone();
        let (_, cx) = cx.add_window_view(move |window, cx| {
            let app = cx.new(|_| TestPaletteHost::default());
            *captured.borrow_mut() = Some(app.clone());
            Root::new(app, window, cx)
        });
        let app = observed.borrow_mut().take().unwrap();
        cx.simulate_resize(size(px(1200.), px(800.)));
        cx.update(|window, cx| {
            ThemeChoice::Midnight.apply(Some(window), cx);
            open_host_palette(&app, window, cx);
        });
        draw(cx);
        (app, cx)
    }

    fn rendered(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is rendered"))
    }

    fn logical(bounds: Bounds<ScaledPixels>, scale: f32) -> Bounds<Pixels> {
        let logical = |value: ScaledPixels| px(value.as_f32() / scale);
        Bounds::from_corners(
            point(logical(bounds.left()), logical(bounds.top())),
            point(logical(bounds.right()), logical(bounds.bottom())),
        )
    }

    struct Painted {
        panel_fills: Vec<Background>,
        panel_edges: Vec<Hsla>,
        list_edges: Vec<Hsla>,
        row_fills: Vec<Background>,
        scroll_fills: Vec<Background>,
    }

    fn painted(cx: &mut VisualTestContext) -> Painted {
        painted_popup(cx, "command-palette-form", "command-palette-results")
    }

    fn painted_popup(
        cx: &mut VisualTestContext,
        form: &'static str,
        list: &'static str,
    ) -> Painted {
        let form = rendered(cx, form);
        let list = rendered(cx, list);
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let quads = window.painted_quads();
            let bordered = |quad: &gpui_kit::Quad| {
                let widths = quad.border_widths;
                [widths.top, widths.right, widths.bottom, widths.left]
                    .iter()
                    .all(|width| px(width.as_f32() / scale) == px(1.))
            };
            let panel = quads
                .iter()
                .filter(|quad| bordered(quad))
                .map(|quad| logical(quad.bounds, scale))
                .filter(|panel| {
                    panel.left() < form.left()
                        && panel.top() < form.top()
                        && panel.right() > form.right()
                        && panel.bottom() > form.bottom()
                })
                .min_by(|a, b| {
                    f32::from(a.size.width * f32::from(a.size.height))
                        .total_cmp(&f32::from(b.size.width * f32::from(b.size.height)))
                })
                .expect("the dialog paints a bordered panel around the palette");
            let at = |bounds: Bounds<Pixels>| {
                quads
                    .iter()
                    .filter(move |quad| logical(quad.bounds, scale) == bounds)
            };
            let edges = |bounds| {
                let mut edges = Vec::new();
                for quad in at(bounds).filter(|quad| bordered(quad)) {
                    if !edges.contains(&quad.border_color) {
                        edges.push(quad.border_color);
                    }
                }
                edges
            };
            let inside = |drawn: Bounds<Pixels>| {
                drawn != list
                    && drawn.left() >= list.left()
                    && drawn.top() >= list.top()
                    && drawn.right() <= list.right()
                    && drawn.bottom() <= list.bottom()
            };
            let track = list.right() - px(1.) - gpui_kit::base::Scrollbar::width();
            let in_track = |drawn: Bounds<Pixels>| {
                drawn.left() >= track && drawn.size.width <= gpui_kit::base::Scrollbar::width()
            };
            let above = quads
                .iter()
                .position(|quad| logical(quad.bounds, scale) == panel)
                .expect("the panel was painted");
            Painted {
                panel_fills: at(panel)
                    .filter(|quad| !quad.background.is_transparent())
                    .map(|quad| quad.background)
                    .collect(),
                panel_edges: edges(panel),
                list_edges: edges(list),
                row_fills: quads[above..]
                    .iter()
                    .filter(|quad| {
                        let drawn = logical(quad.bounds, scale);
                        inside(drawn) && !in_track(drawn) && !quad.background.is_transparent()
                    })
                    .map(|quad| quad.background)
                    .collect(),
                scroll_fills: quads[above..]
                    .iter()
                    .filter(|quad| {
                        let drawn = logical(quad.bounds, scale);
                        inside(drawn) && in_track(drawn) && !quad.background.is_transparent()
                    })
                    .map(|quad| quad.background)
                    .collect(),
            }
        })
    }

    #[gpui::test]
    async fn the_shortcut_list_shows_its_scroll_while_it_holds_more(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        cx.simulate_keystrokes("escape");
        draw(cx);
        for (text, width, height) in [(18, 461., 490.), (13, 1200., 800.)] {
            let at = format!("{text} pt in {width} × {height}");
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(width), px(height)));
            cx.update(|window, cx| open_host_shortcuts(&app, window, cx));
            draw(cx);
            draw(cx);
            let painted = painted_popup(cx, "keyboard-shortcuts-view", "shortcut-help-results");
            assert!(
                !painted.scroll_fills.is_empty(),
                "{at}: the list shows its scroll"
            );
            if text == 13 {
                cx.simulate_input("command palette");
                draw(cx);
                draw(cx);
                let rows = cx.debug_bounds("shortcut-help-row-1");
                assert!(rows.is_some(), "{at}: the search leaves its entry");
                let painted = painted_popup(cx, "keyboard-shortcuts-view", "shortcut-help-results");
                assert_eq!(
                    painted.scroll_fills,
                    Vec::<Background>::new(),
                    "{at}: every row fits, so no scrollbar"
                );
            }
            cx.simulate_keystrokes("escape");
            draw(cx);
            assert!(
                !cx.update(|window, cx| window.has_active_dialog(cx)),
                "{at}"
            );
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }

    #[gpui::test]
    async fn a_search_for_one_shortcut_shows_it_whole_and_counts_one(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
        cx.simulate_resize(size(px(461.), px(490.)));
        cx.update(|window, cx| open_host_shortcuts(&app, window, cx));
        draw(cx);
        draw(cx);
        cx.simulate_input("command palette");
        draw(cx);
        cx.executor().advance_clock(shortcuts::COUNT_REST);
        written::forget();
        draw(cx);
        let list = cx.debug_bounds("shortcut-help-results").expect("the list");
        let full = shortcuts::list_height();
        assert!(
            list.size.height < full,
            "the cap gives the list less than its {full:?}: {list:?}"
        );
        let (top, bottom) = (list.top() + px(1.), list.bottom() - px(1.));
        for part in ["shortcut-help-row-1", "shortcut-help-key-1"] {
            let bounds = cx.debug_bounds(part).unwrap_or_else(|| panic!("{part}"));
            assert!(
                bounds.top() >= top - px(0.5) && bounds.bottom() <= bottom + px(0.5),
                "{part} {bounds:?} whole in the list's {top:?}..{bottom:?}"
            );
        }
        let count = written::get("shortcut-help-count").expect("the count is written");
        assert_eq!(count.node.value(), Some("1 shortcut"), "the count");
        let view = cx
            .debug_bounds("keyboard-shortcuts-view")
            .expect("the view");
        let legend_text = format!(
            "{}{}",
            shortcuts::LEGEND_SEPARATOR,
            shortcuts::modifier_legend()
        );
        let line = cx.update(|window, _| {
            let laid_out = |text: &str| {
                laid_out_text_width(
                    shaped_width(
                        text,
                        appearance::ui_text(12.),
                        window.text_style().font_weight,
                        window,
                    ),
                    window,
                )
            };
            laid_out("1 shortcut") + laid_out(&legend_text)
        });
        match written::get("shortcut-help-legend") {
            Some(legend) => {
                assert_eq!(
                    legend.node.value(),
                    Some(shortcuts::modifier_legend()),
                    "the legend reads the modifier keys"
                );
                let (count, legend) = (
                    count.layout.expect("the count's layout"),
                    legend.layout.expect("the legend's layout"),
                );
                let drawn = px(((legend.x1 - count.x0) / 2.) as f32);
                assert!(
                    line <= view.size.width && drawn <= view.size.width + px(0.5),
                    "the line, {line:?} measured and {drawn:?} drawn, fits the view {view:?}"
                );
            }
            None => assert!(
                line > view.size.width,
                "the count stands alone only where its {line:?} line does not fit the view {view:?}"
            ),
        }
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }

    #[gpui::test]
    async fn the_shortcut_count_keeps_one_line(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        cx.simulate_keystrokes("escape");
        draw(cx);
        let count = shortcuts::listed_shortcuts();
        let (counted, legend) = (
            format!("{count} shortcuts"),
            format!(" · {}", shortcuts::modifier_legend()),
        );
        let (mut alone, mut whole) = (0, 0);
        for scale in [2., 1.5] {
            for text in [13, 18] {
                for width in [400., 461., 640.] {
                    let at = format!("{text} pt in {width} × 490 at scale {scale}");
                    cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
                    cx.simulate_resize(size(px(width), px(490.)));
                    cx.update(|window, _| window.set_scale_factor(scale));
                    cx.update(|window, cx| open_host_shortcuts(&app, window, cx));
                    draw(cx);
                    written::forget();
                    draw(cx);
                    let view = cx
                        .debug_bounds("keyboard-shortcuts-view")
                        .unwrap_or_else(|| panic!("{at}: the view"));
                    let (predicted, line, fits) = cx.update(|window, cx| {
                        let mut style = window.text_style();
                        style.font_size = appearance::ui_text(12.).into();
                        let laid_out = |text: &str| {
                            laid_out_text_width(
                                shaped_width(
                                    text,
                                    appearance::ui_text(12.),
                                    style.font_weight,
                                    window,
                                ),
                                window,
                            )
                        };
                        (
                            shortcuts::help_width(window, cx),
                            style.line_height_in_pixels(window.rem_size()),
                            laid_out(&counted) + laid_out(&legend) <= view.size.width,
                        )
                    });
                    assert!(
                        (view.size.width - predicted).abs() < px(0.01),
                        "{at}: the view is {:?} wide, measured for {predicted:?}",
                        view.size.width
                    );
                    let one_line = |drawn: gpui::accesskit::Rect| {
                        let height = px(((drawn.y1 - drawn.y0) / f64::from(scale)) as f32);
                        assert!(
                            height < line * 1.5,
                            "{at}: {drawn:?} is {height:?} tall, one line {line:?}"
                        );
                    };
                    let status = written::get("shortcut-help-count")
                        .unwrap_or_else(|| panic!("{at}: the count is written"));
                    assert_eq!(
                        status.node.value(),
                        Some(counted.as_str()),
                        "{at}: the count reads what it draws"
                    );
                    let drawn = status.layout.expect("the count's layout");
                    one_line(drawn);
                    match (fits, written::get("shortcut-help-legend")) {
                        (true, Some(shown)) => {
                            whole += 1;
                            let after = shown.layout.expect("the legend's layout");
                            one_line(after);
                            let view_right = f64::from(f32::from(view.right()) * scale);
                            assert!(
                                (after.y0 - drawn.y0).abs() < 0.5
                                    && (after.x0 - drawn.x1).abs() < 0.5
                                    && after.x1 <= view_right + 0.5,
                                "{at}: the legend {after:?} follows the count {drawn:?} on its \
                                 line, inside the view {view:?}"
                            );
                        }
                        (false, None) => alone += 1,
                        (fits, shown) => panic!(
                            "{at}: the legend drawn where it fits ({fits}), not {:?}",
                            shown.map(|shown| shown.layout)
                        ),
                    }
                    cx.simulate_keystrokes("escape");
                    draw(cx);
                }
            }
        }
        assert!(
            alone > 0 && whole > 0,
            "the walk meets the count with its legend ({whole}) and alone ({alone})"
        );
        cx.update(|window, _| window.set_scale_factor(2.));
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }

    #[gpui::test]
    async fn the_shortcut_count_is_announced_only_as_it_changes(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
        cx.simulate_resize(size(px(640.), px(490.)));
        cx.update(|window, cx| open_host_shortcuts(&app, window, cx));
        draw(cx);
        let read = |cx: &mut VisualTestContext| {
            written::forget();
            draw(cx);
            let status = written::get("shortcut-help-status").expect("the status is written");
            assert_eq!(
                written::announced("shortcut-help-status").map(|live| live.live),
                Some(gpui::accesskit::Live::Polite),
                "the status is polite"
            );
            assert_eq!(
                written::announced("shortcut-help-count"),
                None,
                "the count line is no live region of its own"
            );
            (
                status.node.label().map(str::to_owned),
                written::get("shortcut-help-legend").is_some(),
            )
        };
        let opened = format!(
            "{} shortcuts · Command Palette: {}",
            shortcuts::listed_shortcuts(),
            shortcuts::label(shortcuts::ShortcutId::Palette)
        );
        let mut legends = Vec::new();
        for width in [640., 400., 640.] {
            cx.simulate_resize(size(px(width), px(490.)));
            draw(cx);
            let (name, legend) = read(cx);
            assert_eq!(
                name.as_deref(),
                Some(opened.as_str()),
                "in a {width} px window the status keeps its name"
            );
            legends.push(legend);
        }
        assert_eq!(
            legends,
            [true, false, true],
            "the resize brings and takes the legend"
        );
        cx.simulate_input("command palette");
        draw(cx);
        cx.executor().advance_clock(shortcuts::COUNT_REST);
        assert_eq!(
            read(cx).0,
            Some(format!(
                "1 shortcut · Command Palette: {}",
                shortcuts::label(shortcuts::ShortcutId::Palette)
            )),
            "a search changes the count and entry once it rests"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }

    #[gpui::test]
    async fn the_shortcut_hint_lies_whole_inside_the_dialog(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        cx.simulate_keystrokes("escape");
        draw(cx);
        let close = format!(
            "dialog-dismiss: {}",
            shortcuts::DialogKeys::Shortcuts.dismiss()
        )
        .leak();
        let drawn = |id: &str, at: &str| {
            let node = written::get(id).unwrap_or_else(|| panic!("{at}: {id} is written"));
            let laid = node.layout.expect("its layout");
            let shown = node
                .node
                .bounds()
                .unwrap_or_else(|| panic!("{at}: {id} is drawn"));
            (node, laid, shown)
        };
        let whole = |laid: gpui::accesskit::Rect, shown: gpui::accesskit::Rect| {
            laid.y1 > laid.y0
                && (shown.y0 - laid.y0).abs() < 0.5
                && (shown.y1 - laid.y1).abs() < 0.5
        };
        let status_is_drawn = |at: &str| {
            let (status, laid, shown) = drawn("shortcut-help-status", at);
            let (_, _, hint) = drawn("shortcut-help-keys", at);
            assert!(
                whole(laid, shown) && laid.y1 <= hint.y1 + 0.5,
                "{at}: the dialog's status laid out {laid:?} is drawn, not {shown:?}, \
                 within the column drawn to {}",
                hint.y1
            );
            assert!(
                status.node.label().is_some_and(|name| name.contains(": ")),
                "{at}: the status names the selected entry, not {:?}",
                status.node.label()
            );
            assert_eq!(
                written::announced("shortcut-help-status").map(|live| live.live),
                Some(gpui::accesskit::Live::Polite),
                "{at}: the status is a polite live region"
            );
        };
        let mut floor = false;
        for scale in [2., 1.5] {
            for text in [13, 18] {
                let at = format!("{text} pt at scale {scale}");
                cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
                cx.simulate_resize(size(px(461.), px(490.)));
                cx.update(|window, _| window.set_scale_factor(scale));
                cx.update(|window, cx| open_host_shortcuts(&app, window, cx));
                draw(cx);
                draw(cx);
                let mut height = 490.;
                loop {
                    let at = format!("{at} in 461 × {height}");
                    written::forget();
                    draw(cx);
                    let (_, laid, shown) = drawn("shortcut-help-keys", &at);
                    assert!(
                        whole(laid, shown),
                        "{at}: the hint laid out {laid:?} is drawn whole, not {shown:?}"
                    );
                    let close = cx.debug_bounds(close).expect("Close");
                    assert!(
                        laid.y1 <= f64::from(f32::from(close.top()) * scale) + 0.5,
                        "{at}: the hint {laid:?} ends above Close {close:?}"
                    );
                    status_is_drawn(&at);
                    let list = cx.debug_bounds("shortcut-help-results").expect("the list");
                    if text == 13 || list.size.height <= shortcuts::list_floor() + px(0.01) {
                        floor |= text == 18;
                        break;
                    }
                    height -= 0.125;
                    assert!(height > 440., "{at}: the list reaches its floor");
                    cx.simulate_resize(size(px(461.), px(height)));
                    cx.update(|window, _| window.set_scale_factor(scale));
                    draw(cx);
                }
                cx.simulate_resize(size(px(461.), px(400.)));
                cx.update(|window, _| window.set_scale_factor(scale));
                draw(cx);
                written::forget();
                draw(cx);
                status_is_drawn(&format!("{at} in 461 × 400"));
                cx.simulate_keystrokes("escape");
                draw(cx);
            }
        }
        assert!(floor, "the walk meets the list at its floor");
        cx.update(|window, _| window.set_scale_factor(2.));
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }

    #[gpui::test]
    async fn a_one_match_search_shows_its_heading_and_entry_whole(cx: &mut TestAppContext) {
        const NATIVE_LIST: Pixels = px(99.);
        let (app, cx) = hub(cx);
        cx.simulate_keystrokes("escape");
        draw(cx);
        for text in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(461.), px(490.)));
            cx.update(|window, cx| open_host_shortcuts(&app, window, cx));
            draw(cx);
            draw(cx);
            let mut height = 490.;
            while cx
                .debug_bounds("shortcut-help-results")
                .expect("the list")
                .size
                .height
                < NATIVE_LIST
            {
                height += 1.;
                assert!(height <= 560., "{text} pt: a list of {NATIVE_LIST:?}");
                cx.simulate_resize(size(px(461.), px(height)));
                draw(cx);
                draw(cx);
            }
            let at = format!("{text} pt in 461 × {height}");
            cx.simulate_input("command palette");
            draw(cx);
            draw(cx);
            let list = cx.debug_bounds("shortcut-help-results").expect("the list");
            let (top, bottom) = (list.top() + px(1.), list.bottom() - px(1.));
            let heading = cx
                .debug_bounds("shortcut-help-heading-0")
                .unwrap_or_else(|| panic!("{at}: the heading is drawn"));
            let entry = cx
                .debug_bounds("shortcut-help-row-1")
                .unwrap_or_else(|| panic!("{at}: the entry is drawn"));
            assert!(
                heading.size.height < entry.size.height,
                "{at}: the heading {heading:?} is shorter than its entry {entry:?}"
            );
            for (part, bounds) in [
                ("the heading", heading),
                ("the entry", entry),
                (
                    "the key chip",
                    cx.debug_bounds("shortcut-help-key-1")
                        .expect("the key chip"),
                ),
            ] {
                assert!(
                    bounds.top() >= top - px(0.5) && bounds.bottom() <= bottom + px(0.5),
                    "{at}: {part} {bounds:?} whole in the list's {top:?}..{bottom:?}"
                );
            }
            cx.simulate_keystrokes("escape");
            draw(cx);
            assert!(
                !cx.update(|window, cx| window.has_active_dialog(cx)),
                "{at}"
            );
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }

    #[gpui::test]
    fn the_palette_floats_on_the_menus_raised_surface_and_edge(cx: &mut TestAppContext) {
        let (_, cx) = hub(cx);
        for (name, palette) in appearance::test_palettes() {
            cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
            draw(cx);
            let (surface, edge) = cx.update(|_, cx| {
                (
                    Theme::global(cx).popover,
                    gpui_kit::component::popover_ring(cx),
                )
            });
            assert_eq!(surface, Hsla::from(rgb(palette.raised())), "{name} menus");
            assert_eq!(edge, Hsla::from(rgb(palette.raised_edge())), "{name} menus");
            let painted = painted(cx);
            assert_eq!(
                painted.panel_fills,
                vec![Background::from(surface)],
                "{name} surface"
            );
            assert_eq!(painted.panel_edges, vec![edge], "{name} edge");
            assert_eq!(painted.list_edges, vec![edge], "{name} list edge");
            assert_eq!(
                painted.row_fills,
                vec![Background::from(Hsla::from(rgb(palette.selected)))],
                "{name} rows"
            );
        }
    }

    #[gpui::test]
    fn key_chips_keep_their_edge_on_the_selected_row(cx: &mut TestAppContext) {
        use appearance::custom::contrast;
        let (app, cx) = hub(cx);
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.update(|window, cx| open_host_shortcuts(&app, window, cx));
        draw(cx);
        let mut failures = Vec::new();
        for (name, palette) in appearance::test_palettes() {
            cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
            draw(cx);
            for (row, fill, beneath) in [
                (1, Some(palette.selected), palette.selected),
                (2, None, palette.raised()),
            ] {
                let bounds = rendered(cx, format!("shortcut-help-row-{row}").leak());
                let fills = appearance::painted_row(cx, bounds).0;
                let expected: Vec<_> = fill
                    .map(|fill| Background::from(Hsla::from(rgb(fill))))
                    .into_iter()
                    .collect();
                if fills != expected {
                    failures.push(format!("{name}: row {row} fills {fills:?}"));
                }
                let edges = painted_edges(cx, format!("shortcut-help-key-{row}").leak());
                match edges[..] {
                    [edge] => {
                        let ratio = contrast(appearance::packed(edge), beneath);
                        if ratio < 1.4 {
                            failures.push(format!(
                                "{name}: row {row}'s chip edge #{:06x} on #{beneath:06x} {ratio:.3}:1",
                                appearance::packed(edge)
                            ));
                        }
                    }
                    _ => failures.push(format!("{name}: row {row}'s chip edges {edges:?}")),
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    fn highlighted(cx: &mut VisualTestContext, rows: usize) -> Vec<usize> {
        let bounds: Vec<_> = (0..rows)
            .map(|row| cx.debug_bounds(format!("palette-command-{row}").leak()))
            .collect();
        cx.update(|window, cx| {
            let fill = Background::from(Hsla::from(rgb(palette(cx).selected)));
            let scale = window.scale_factor();
            let quads = window.painted_quads();
            (0..rows)
                .filter(|&row| {
                    bounds[row].is_some_and(|bounds| {
                        quads.iter().any(|quad| {
                            quad.background == fill && logical(quad.bounds, scale) == bounds
                        })
                    })
                })
                .collect()
        })
    }

    #[gpui::test]
    fn the_highlight_starts_on_the_first_available_command(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        cx.update(|window, cx| appearance::ThemeChoice::Midnight.apply(Some(window), cx));
        draw(cx);
        let availability = cx.read(|cx| app.read(cx).availability.clone());
        let available = |results: &[usize]| {
            results
                .iter()
                .map(|&index| COMMANDS[index].id.reason(&availability).is_none())
                .collect::<Vec<_>>()
        };
        assert!(available(&matches(""))[0]);
        assert_eq!(highlighted(cx, 7), vec![0], "on opening");

        cx.simulate_input("show");
        draw(cx);
        let rows = available(&matches("show"));
        let first = rows
            .iter()
            .position(|&available| available)
            .expect("a match runs on the hub");
        assert!(
            first > 0 && first < 7,
            "the first match is unavailable: {rows:?}"
        );
        assert_eq!(
            highlighted(cx, rows.len().min(7)),
            vec![first],
            "after typing"
        );

        cx.simulate_keystrokes("up");
        draw(cx);
        assert!(!rows[first - 1]);
        assert_eq!(
            highlighted(cx, rows.len().min(7)),
            vec![first - 1],
            "after Up"
        );
    }

    #[gpui::test]
    fn a_disabled_open_command_keeps_its_shape_on_the_raised_surface(cx: &mut TestAppContext) {
        use appearance::custom::contrast;
        let (_, cx) = hub(cx);
        cx.simulate_input("show");
        cx.simulate_keystrokes("up");
        draw(cx);
        let mut failures = Vec::new();
        let mut place = None;
        for (name, palette) in appearance::test_palettes() {
            cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
            draw(cx);
            let open = cx
                .debug_bounds("run-palette-command")
                .expect("Open command");
            assert_eq!(
                *place.get_or_insert(open),
                open,
                "{name} moves Open command"
            );
            let edges = painted_edges(cx, "run-palette-command");
            let edge = palette.disabled_edge();
            if edges != [gpui_kit::Hsla::from(gpui_kit::rgb(edge))]
                || contrast(edge, palette.raised()) < 1.5
            {
                failures.push(format!("{name}: edges {edges:?}, not #{edge:06x}"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[gpui::test]
    fn an_unavailable_commands_title_is_regular(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        cx.simulate_input("show");
        draw(cx);
        let availability = cx.read(|cx| app.read(cx).availability.clone());
        let results = matches("show");
        let shown = results.len().min(7);
        let mut kinds = (false, false);
        for (row, &index) in results[..shown].iter().enumerate() {
            let command = COMMANDS[index];
            let available = command.id.reason(&availability).is_none();
            if available {
                kinds.0 = true;
            } else {
                kinds.1 = true;
            }
            assert_eq!(
                appearance::drawn_weight(&format!("palette-command-title-{row}")),
                Some(if available {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                }),
                "{}, available: {available}",
                command.label
            );
        }
        assert_eq!(kinds, (true, true), "both kinds of row are shown");
    }
}
