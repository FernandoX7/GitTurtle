use super::*;
use core::prelude::v1::test;
use custom::contrast;
use gpui_kit as gpui;
use gpui_kit::{component::Theme, *};

fn small_label_failures(name: &str, what: &str, label: u32, surfaces: &[u32]) -> Option<String> {
    let low = surfaces
        .iter()
        .map(|&surface| (surface, contrast(label, surface)))
        .filter(|&(_, ratio)| ratio < LABEL_RULE + LABEL_MARGIN)
        .map(|(surface, ratio)| format!("{surface:06x} {ratio:.2}:1"))
        .collect::<Vec<_>>();
    (!low.is_empty()).then(|| format!("{name} {what} {label:06x} on {}", low.join(", ")))
}

/// History's reference badge draws its label in its graph lane's color on a
/// tint of that color, and the lanes are fitted only as graphics, to 3:1:
/// on the selected row Omarchy Catppuccin Latte's first lane read 2.95:1.
/// Every palette's badge labels clear the text rule with the margin on
/// their tint over each History row surface, and a lane that already does
/// keeps its own color. The applied palette installs them.
#[gpui::test]
fn every_palette_fits_history_reference_labels_on_their_tint(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_kit::init);
    let mut failures = Vec::new();
    let mut lanes_below = 0;
    for (name, palette) in test_palettes() {
        let labels = cx.update(|cx| {
            palette.apply(palette.is_light(), None, cx);
            labels(cx)
        });
        assert_eq!(labels, Labels::fit(palette), "{name} installs its labels");
        let rows = [
            palette.canvas,
            palette.hover,
            palette.selected,
            palette.row_hover(true),
        ];
        for (lane, (color, label)) in crate::graph::palette_colors(palette)
            .into_iter()
            .zip(labels.refs)
            .enumerate()
        {
            let tint = Rgba {
                a: REF_TINT_ALPHA as f32 / 255.,
                ..rgb(color)
            };
            let badges = rows.map(|row| composite(tint, row));
            let own = small_label_failures(name.as_str(), "", color, &badges);
            lanes_below += usize::from(own.is_some());
            if own.is_none() {
                assert_eq!(label, color, "{name} lane {lane} keeps its color");
            }
            failures.extend(small_label_failures(
                &name,
                &format!("lane {lane}"),
                label,
                &badges,
            ));
        }
    }
    assert!(lanes_below > 0, "some lane needs its label fitted");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The surfaces a disabled control's label rests on, by name: the page's
/// surfaces and the raised menu surface.
fn disabled_label_surfaces(palette: Palette) -> [(&'static str, u32); 4] {
    [
        ("canvas", palette.canvas),
        ("panel", palette.panel),
        ("subtle", palette.subtle),
        ("menu", palette.raised()),
    ]
}

/// The disabled Buttons [`DisabledControls`] draws, by kind: the kit's
/// secondary (Fetch and Pull) and primary (Push, Commit), the shared helper
/// at rest and selected (a dialog's default action), the kit's ghost, and
/// its default Button with no variant (Settings' Save). A dialog's Cancel
/// is the bordered secondary (`tags::dialog_cancel`).
const DISABLED_BUTTONS: [&str; 6] = [
    "secondary",
    "primary",
    "control",
    "control-selected",
    "ghost",
    "default",
];

/// `kind-surface`, the debug selector [`DisabledControls`] gives a Button.
fn disabled_selector(kind: &str, surface: &str) -> &'static str {
    Box::leak(format!("{kind}-{surface}").into_boxed_str())
}

/// Each kind of disabled Button and a disabled Settings switch row, in a
/// row on each of [`disabled_label_surfaces`] of the applied palette.
struct DisabledControls;

impl gpui::Render for DisabledControls {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        use gpui_kit::component::button::{Button, ButtonVariants as _};
        use gpui_kit::component::{Disableable as _, Selectable as _};
        use gpui_kit::{InteractiveElement as _, ParentElement as _, div};

        let surfaces = disabled_label_surfaces(palette(cx));
        div()
            .flex()
            .flex_col()
            .children(surfaces.map(|(surface, color)| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p_2()
                    .bg(rgb(color))
                    .children(DISABLED_BUTTONS.map(|kind| {
                        let button = Button::new(disabled_selector(kind, surface))
                            .debug_selector(move || format!("{kind}-{surface}"))
                            .label("Push");
                        match kind {
                            "secondary" => button.secondary(),
                            "primary" => button.primary(),
                            "control" => button.with_variant(control_button_variant(false)),
                            "control-selected" => button
                                .with_variant(control_button_variant(true))
                                .selected(true),
                            "ghost" => button.ghost(),
                            _ => button,
                        }
                        .disabled(true)
                    }))
                    // Follow system appearance's row as Settings draws
                    // it, its title the switch's label.
                    .child(
                        crate::settings::switch_row(
                            disabled_selector("switch", surface),
                            crate::settings::FOLLOW_SYSTEM,
                            crate::settings::FOLLOW_SYSTEM,
                            "Omarchy follows your desktop theme",
                            &[],
                            cx,
                        )
                        .disabled(true),
                    )
            }))
    }
}

/// Disabled Buttons, Switch labels, menu items with their shortcuts and
/// command palette rows share one dim, `Palette::disabled_label`, which the
/// kit's `disabled_foreground` returns. There were two, and in light
/// palettes both fell near 2:1: Buttons and menus drew `muted` at half
/// strength (Omarchy Catppuccin Latte's disabled Push 2.06:1, Flexoki
/// Light's toolbar 2.12:1), and Switch labels `text` at half (the Follow
/// system label 2.35:1 in Latte). In every palette the dim reads 3:1 on
/// every surface a disabled label rests on, the page's and the menu's, and
/// on the fill each disabled Button paints there, the kit's default
/// Button's translucent one included: that one was left out of the fit, so
/// Midnight's disabled Save on Settings' card read 3.002:1, under 3
/// natively, and Nord's and Solarized Dark's below 3:1. It keeps the margin
/// 1x rendering takes above that, unless the first step that does would
/// break the 60% bound below (Kanagawa Lotus's highlighted row), and
/// Midnight keeps it. Where it had to move off half strength it reads no
/// more than 0.15 above its floor on its closest surface, about 3:1. It keeps
/// at most 60% of enabled secondary text's contrast on each of those and
/// on the selected row (a highlighted disabled command), so disabled stays
/// clearly fainter than enabled text.
#[gpui::test]
fn every_palette_shares_one_disabled_dim_that_reads_three_to_one(cx: &mut gpui::TestAppContext) {
    use gpui_kit::component::switch;

    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| DisabledControls);
    let mut failures = Vec::new();
    let (mut moved, mut kept) = (0, 0);
    for (name, palette) in test_palettes() {
        cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let (dim, switch_label) = cx.update(|_, cx| {
            (
                Theme::global(cx).disabled_foreground(),
                switch::disabled_label_color(cx),
            )
        });
        assert_eq!(
            dim,
            Hsla::from(gpui_rgba(palette.disabled_label())),
            "{name} dim"
        );
        assert_eq!(switch_label, dim, "{name} Switch label");
        // A disabled Settings switch's title, its label, draws in it.
        assert_eq!(
            drawn_color(&format!(
                "setting-title: {}",
                crate::settings::FOLLOW_SYSTEM
            )),
            Some(dim),
            "{name} disabled switch's title"
        );
        let dim = dim.to_rgb();
        // The dim's contrast on `beneath`, recording a failure where it
        // keeps more than 60% of enabled secondary text's.
        let check = |failures: &mut Vec<String>, what: &str, beneath: u32| {
            let disabled = contrast(composite(dim, beneath), beneath);
            let enabled = contrast(palette.muted, beneath);
            if disabled > enabled * DISABLED_SHARE {
                failures.push(format!(
                    "{name} {what} {beneath:06x}: disabled {disabled:.2}:1, secondary text {enabled:.2}:1"
                ));
            }
            disabled
        };
        // A Switch's label and a menu item's lie on the surface itself,
        // a disabled Button's on the fills it paints there.
        let mut readings = Vec::new();
        for (surface, color) in disabled_label_surfaces(palette) {
            readings.push((format!("label on the {surface}"), color));
            for kind in DISABLED_BUTTONS {
                let bounds = cx
                    .debug_bounds(disabled_selector(kind, surface))
                    .expect("the button");
                let (fills, _) = painted_button(cx, bounds);
                let painted = fills.iter().fold(color, |beneath, fill| {
                    composite(fill.as_solid().expect("a solid fill").to_rgb(), beneath)
                });
                readings.push((format!("{kind} on the {surface}"), painted));
            }
        }
        let mut lowest = f64::MAX;
        for (what, beneath) in &readings {
            let disabled = check(&mut failures, what, *beneath);
            lowest = lowest.min(disabled);
            if disabled < DISABLED_LABEL {
                failures.push(format!("{name} {what} {beneath:06x}: {disabled:.3}:1"));
            }
        }
        let on_selected = check(&mut failures, "highlighted row", palette.selected);
        if on_selected < 1.5 {
            failures.push(format!("{name} highlighted row {on_selected:.2}:1"));
        }
        // Below the margin only where the first stronger step that keeps
        // it would take more than 60% of secondary text's contrast.
        let floor = if lowest >= DISABLED_LABEL + DISABLED_LABEL_MARGIN {
            kept += 1;
            DISABLED_LABEL + DISABLED_LABEL_MARGIN
        } else {
            let stronger = (1..=16u8)
                .map(|step| Rgba {
                    a: dim.a + f32::from(step) / 64.,
                    ..dim
                })
                .take_while(|layer| layer.a <= 0.75)
                .find(|&layer| {
                    readings.iter().all(|&(_, beneath)| {
                        contrast(composite(layer, beneath), beneath)
                            >= DISABLED_LABEL + DISABLED_LABEL_MARGIN
                    })
                });
            let fainter = |layer: Rgba| {
                readings
                    .iter()
                    .map(|&(_, beneath)| beneath)
                    .chain([palette.selected])
                    .all(|beneath| {
                        contrast(composite(layer, beneath), beneath)
                            <= contrast(palette.muted, beneath) * DISABLED_SHARE
                    })
            };
            if stronger.is_some_and(fainter) {
                failures.push(format!(
                    "{name} reads {lowest:.3}:1 at its closest, where {stronger:?} keeps the margin"
                ));
            }
            DISABLED_LABEL
        };
        if name == "Midnight" && floor == DISABLED_LABEL {
            failures.push(format!("Midnight reads {lowest:.3}:1 at its closest"));
        }
        if palette.disabled_label().a > 0.5 {
            moved += 1;
            if lowest > floor + 0.15 {
                failures.push(format!("{name} reads {lowest:.2}:1 at its closest"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(moved > 0, "some palette needs more than half strength");
    assert!(kept > 0, "some palette keeps the margin");
}

/// A disabled primary Button (Push, Commit) rests on the neutral fill a
/// disabled secondary one does, the opaque `subtle` beside it, as does the
/// shared helper's selected look (the command palette's Open command). The
/// primary drew a 15% tint of the accent instead, grey #2a292f in Omarchy
/// Retro-82's navy toolbar beside a navy Fetch, and the helper, where a
/// palette moves its label (Omarchy Catppuccin Latte), drew no fill at all.
/// Every palette, on each page surface and the menu's.
#[gpui::test]
fn every_palette_rests_disabled_primary_buttons_on_the_neutral_fill(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| DisabledControls);
    let mut failures = Vec::new();
    for (name, palette) in test_palettes() {
        cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let neutral = vec![Background::from(Hsla::from(rgb(palette.subtle)))];
        for (surface, _) in disabled_label_surfaces(palette) {
            for kind in ["secondary", "primary", "control-selected"] {
                let bounds = cx
                    .debug_bounds(disabled_selector(kind, surface))
                    .expect("the button");
                let (fills, _) = painted_button(cx, bounds);
                if fills != neutral {
                    failures.push(format!("{name} {kind} on the {surface}: {fills:?}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A disabled Button that keeps a fill, the kit's secondary (Fetch, a
/// disabled Cancel) and primary (Push, a dialog's default action) and
/// the shared helper's selected look (Open command), keeps its shape with
/// the kit's disabled edge on each page surface and the menu's, a
/// dialog's canvas among them, in every palette: its neutral `subtle`
/// fill stood 1.03 to 1.05:1 off the dialog in Rosé Pine, Graphite,
/// Midnight, Braden and Ember, and no more than 1.34:1 off any surface,
/// so it drew only its dim label. The edge holds 1.5:1 against each
/// surface and the fill, and stays fainter than the dialog Cancel's
/// edge; the Buttons that turn transparent, the shared helper at rest and
/// the ghost, draw none. With More contrast on, each disabled Button
/// draws the same edge, the palette's own 1.5:1 fit, which reads below
/// the 3:1 resting edge every enabled control on a fill gains, on every
/// surface: taken from the adjusted `border`, it was the resting edge
/// itself (Midnight's #606976 on Delete branch… and Rename… beside it).
#[gpui::test]
fn every_disabled_button_that_keeps_a_fill_keeps_its_shape_with_an_edge(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| DisabledControls);
    let mut failures = Vec::new();
    for (palette_name, palette) in test_palettes() {
        for more in [false, true] {
            let name = if more {
                format!("{palette_name} with More contrast")
            } else {
                palette_name.clone()
            };
            cx.update(|window, cx| {
                set_more_contrast(more, cx);
                palette.apply(palette.is_light(), Some(window), cx);
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let applied = if more {
                palette.with_more_contrast()
            } else {
                palette
            };
            let edge = palette.disabled_edge();
            for (surface, color) in disabled_label_surfaces(palette) {
                for kind in DISABLED_BUTTONS {
                    let expected = match kind {
                        "secondary" | "primary" | "control-selected" => {
                            vec![Hsla::from(rgb(edge))]
                        }
                        // The kit's default Button keeps a border of its own.
                        "default" => continue,
                        _ => Vec::new(),
                    };
                    let edges =
                        crate::views::tests::painted_edges(cx, disabled_selector(kind, surface));
                    if edges != expected {
                        failures.push(format!("{name} {kind} on the {surface}: {edges:?}"));
                    }
                }
                let ratio = contrast(edge, color);
                if ratio < DISABLED_EDGE {
                    failures.push(format!("{name}: #{edge:06x} {ratio:.3}:1 on the {surface}"));
                }
                let resting = applied.resting_edge();
                let enabled = contrast(resting, color);
                if more && ratio >= enabled {
                    failures.push(format!(
                        "{name}: #{edge:06x} {ratio:.3}:1 on the {surface}, no fainter than \
                         the resting edge #{resting:06x} at {enabled:.3}:1"
                    ));
                }
            }
            let on_fill = contrast(edge, palette.subtle);
            if on_fill < DISABLED_EDGE {
                failures.push(format!("{name}: #{edge:06x} {on_fill:.3}:1 on its fill"));
            }
            let cancel = contrast(applied.dialog_edge(), palette.canvas);
            if contrast(edge, palette.canvas) >= cancel {
                failures.push(format!("{name}: #{edge:06x} no fainter than Cancel's edge"));
            }
        }
    }
    cx.update(|_, cx| set_more_contrast(false, cx));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The surfaces dividers and the edges fitted from them rest on, by name.
fn more_contrast_edge_surfaces(palette: Palette) -> [(&'static str, u32); 4] {
    [
        ("canvas", palette.canvas),
        ("panel", palette.panel),
        ("subtle", palette.subtle),
        ("raised", palette.raised()),
    ]
}

/// The selectors the width walk (`width_walk`) and the layout grid
/// (`layout_grid`) read: what More contrast must leave where it is.
const LAID_OUT: &[&str] = &[
    "branch-edge",
    "branch-edge-line",
    "changed-files-count",
    "changed-files-header",
    "changed-files-label",
    "changes-count-badge",
    "changes-tab",
    "code-editor",
    "commit-composer",
    "commit-description",
    "commit-inspector",
    "commit-inspector-files",
    "commit-message-toolbar",
    "commit-message-viewport",
    "commit-recovery-menu",
    "commit-staged",
    "commit-staged-count",
    "commit-title",
    "commit-title-counter",
    "compare-footer",
    "compare-toolbar",
    "copy-commit",
    "current-branch",
    "custom-themes-card",
    "edge-add-remote",
    "edge-create-branch",
    "files-pane",
    "git-actions",
    "git-actions-toggle",
    "history-clear-search",
    "history-column-0",
    "history-column-1",
    "history-column-2",
    "history-column-3",
    "history-column-4",
    "history-column-5",
    "history-empty-state",
    "history-list-edge",
    "history-no-match-line",
    "history-pane",
    "history-scope-count",
    "history-scope-name",
    "history-scope-toolbar",
    "history-search",
    "history-search-controls",
    "history-search-summary",
    "history-sidebar",
    "image-system-preview-0",
    "image-system-preview-1",
    "local-refresh-details",
    "local-refresh-warning",
    "main-menu",
    "navigation-filter",
    "navigation-hint",
    "nav-mode-local",
    "nav-mode-remote",
    "nav-mode-worktrees",
    "open-blame",
    "preview-content",
    "preview-file-path",
    "project-pane",
    "project-pane-tree",
    "repository-header",
    "repository-navigation",
    "repository-rail",
    "repository-tab-0",
    "repository-tab-strip",
    "repository-workspaces",
    "retry-local-refresh",
    "selected-changed-file",
    "settings-repository-identity",
    "settings-scroll",
    "settings-section: Appearance",
    "settings-section: Git identity",
    "settings-section: History columns",
    "settings-section: Projects",
    "stage-all",
    "staged-heading-count",
    "status-hints",
    "status-line",
    "system-preview-0",
    "system-preview-1",
    "text-mode-menu",
    "unstage-all",
    "unstaged-heading-count",
    "working-header",
    "working-header-count",
    "working-header-label",
    "working-pane",
    "working-toolbar",
];

/// The full header's controls but Changes, which [`LAID_OUT`] holds:
/// what More contrast must leave where it is in the header, so a control
/// that grows there names itself rather than the controls it moves.
const HEADER_ROW: &[&str] = &[
    "page-back",
    "repository-heading",
    "history-tab",
    "pull-requests",
    "projects",
    "profile-button",
    "settings",
];

/// A squeezed full-header width where the full header's repository heading
/// takes less than its most and more than its least at 13 and 18 pt with the
/// width walk's identity, which [`crate::width_walk::open`] lands, so it gives
/// up or takes whatever any control in its row gains or loses and the controls
/// after it move, on every platform. In 1,480 px it takes its most at 13 pt,
/// the spacer taking up a control that grows there.
const SQUEEZED_HEADER_WIDTH: f32 = 1000.;

/// More contrast recolors and moves nothing. On the fixture in History,
/// then Compare, then Settings, in a 1,480 × 973 window, a 1,000 × 973
/// one ([`SQUEEZED_HEADER_WIDTH`]) and a 461 × 490 half tile, at 13 and
/// 18 pt, every selector of [`LAID_OUT`] and [`HEADER_ROW`] keeps its
/// bounds with More contrast on and off, the window drawn whole
/// (Settings is a cached view) with motion reduced and the repository's
/// identity landed and quiet reads held ([`crate::width_walk::open`]):
/// left to land later, the identity once grew the profile picker
/// between the two passes on a macOS host, More contrast blamed.
#[gpui::test]
async fn more_contrast_moves_nothing_on_any_page(cx: &mut gpui::TestAppContext) {
    use crate::width_walk;
    let (_fixture, app, cx, _) = width_walk::open(width_walk::Page::History, cx).await;
    assert_eq!(
        app.read_with(cx, |app, _| app.profile_title()),
        "Walk Fixture",
        "the walk's identity has landed before anything is measured"
    );
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let mut moved = Vec::new();
    for page in ["History", "Compare", "Settings"] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| match page {
                "Compare" => {
                    let readme = app
                        .files
                        .iter()
                        .position(|file| file.path() == std::path::Path::new("README.md"))
                        .expect("README.md among the commit's files");
                    app.select_file(readme, window, cx);
                }
                "Settings" => app.show_settings(window, cx),
                _ => {}
            })
        });
        crate::views::tests::settle(&app, cx).await;
        let mut drawn = 0;
        for (width, height) in [(1480., 973.), (SQUEEZED_HEADER_WIDTH, 973.), (461., 490.)] {
            for text in [13, 18] {
                cx.update(|window, cx| apply_text_sizes(text, DEFAULT_CODE_TEXT_SIZE, window, cx));
                cx.simulate_resize(gpui::size(px(width), px(height)));
                let [off, on] = [false, true].map(|on| {
                    cx.update(|_, cx| {
                        set_more_contrast(on, cx);
                        ThemeChoice::Midnight.apply(None, cx);
                    });
                    width_walk::frame(cx);
                    app.update(cx, |_, cx| cx.notify());
                    width_walk::frame(cx);
                    cx.update(|window, cx| {
                        window.refresh();
                        window.draw(cx).clear(cx);
                    });
                    LAID_OUT
                        .iter()
                        .chain(HEADER_ROW)
                        .map(|&selector| (selector, cx.debug_bounds(selector)))
                        .collect::<Vec<_>>()
                });
                if width == SQUEEZED_HEADER_WIDTH && page != "Settings" {
                    let heading = cx
                        .debug_bounds("repository-heading")
                        .unwrap_or_else(|| panic!("{page} at {text} pt draws the heading"));
                    let (least, most) = (ui_size(100.), ui_size(200.));
                    assert!(
                        heading.size.width > least + px(1.) && heading.size.width < most - px(1.),
                        "{page} {width}x{height} at {text} pt: the heading {heading:?} takes \
                         less than its most {most:?} and more than its least {least:?}"
                    );
                }
                drawn += off.iter().filter(|(_, bounds)| bounds.is_some()).count();
                for ((selector, off), (_, on)) in off.into_iter().zip(on) {
                    if off != on {
                        moved.push(format!(
                            "{page} {width}x{height} at {text} pt: {selector} {off:?} -> {on:?}"
                        ));
                    }
                }
            }
        }
        assert!(drawn >= 4 * 5, "{page} draws {drawn} of the selectors");
    }
    cx.update(|window, cx| {
        set_more_contrast(false, cx);
        apply_text_sizes(
            DEFAULT_INTERFACE_TEXT_SIZE,
            DEFAULT_CODE_TEXT_SIZE,
            window,
            cx,
        )
    });
    assert!(moved.is_empty(), "{}", moved.join("\n"));
}

/// The controls [`RestingControls`] draws, by kind: History's selected
/// and unselected mode toggles (`crate::button`, through `button_frame`),
/// the action bar's Fetch, a kit secondary Button (`workspace::action_frame`),
/// Settings' Save (the kit's default Button, which draws its own border),
/// a Settings switch row, unchecked, and a text field.
const RESTING_CONTROLS: [&str; 6] = [
    "selected",
    "unselected",
    "secondary",
    "default",
    "switch",
    "field",
];

/// `kind-surface`, the debug selector and ID [`RestingControls`] gives a
/// control, made once.
fn resting_selector(kind: &'static str, surface: &'static str) -> &'static str {
    thread_local! {
        static SELECTORS: std::cell::RefCell<
            std::collections::HashMap<(&'static str, &'static str), &'static str>,
        > = Default::default();
    }
    SELECTORS.with(|selectors| {
        *selectors
            .borrow_mut()
            .entry((kind, surface))
            .or_insert_with(|| disabled_selector(kind, surface))
    })
}

/// Each of [`RESTING_CONTROLS`], enabled and as the app builds it, in a
/// row on each of [`more_contrast_edge_surfaces`] of the applied palette,
/// selected as `kind-surface`, with a focus handle of its own.
struct RestingControls {
    focus: std::collections::HashMap<&'static str, gpui::FocusHandle>,
    fields: Vec<gpui::Entity<gpui_kit::component::input::InputState>>,
}

impl RestingControls {
    fn new(window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        use gpui_kit::component::input::InputState;
        use gpui_kit::{AppContext as _, Focusable as _};

        let (mut focus, mut fields) = (std::collections::HashMap::new(), Vec::new());
        for (surface, _) in more_contrast_edge_surfaces(palette(cx)) {
            for kind in RESTING_CONTROLS {
                focus.insert(resting_selector(kind, surface), cx.focus_handle());
            }
            let field = cx.new(|cx| InputState::new(window, cx).placeholder("Filter"));
            focus.insert(
                resting_selector("field", surface),
                field.read(cx).focus_handle(cx),
            );
            fields.push(field);
        }
        Self { focus, fields }
    }
}

impl gpui::Render for RestingControls {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        use gpui_kit::component::button::Button;
        use gpui_kit::component::input::Input;
        use gpui_kit::{InteractiveElement as _, ParentElement as _, div};

        let surfaces = more_contrast_edge_surfaces(palette(cx));
        div()
            .flex()
            .flex_col()
            .children(surfaces.into_iter().zip(self.fields.clone()).map(
                |((surface, color), field)| {
                    let id = move |kind: &'static str| resting_selector(kind, surface);
                    let focus = |kind: &'static str| self.focus[id(kind)].clone();
                    let selector = move |kind: &'static str| move || id(kind).into();
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .p_2()
                        .bg(rgb(color))
                        .child(
                            crate::button(id("selected"), "Local", "", true)
                                .track_focus(&focus("selected"))
                                .debug_selector(selector("selected")),
                        )
                        .child(
                            crate::button(id("unselected"), "Remote", "", false)
                                .track_focus(&focus("unselected"))
                                .debug_selector(selector("unselected")),
                        )
                        .child(
                            crate::workspace::action_frame(id("secondary"))
                                .label("Fetch")
                                .track_focus(&focus("secondary"))
                                .debug_selector(selector("secondary")),
                        )
                        .child(
                            // Mirrors `settings.rs`'s Save chain: the kit's default Button.
                            Button::new(id("default"))
                                .label("Save")
                                .track_focus(&focus("default"))
                                .debug_selector(selector("default")),
                        )
                        .child(
                            div().w(px(260.)).debug_selector(selector("switch")).child(
                                crate::settings::switch_row(
                                    id("switch"),
                                    crate::settings::FOLLOW_SYSTEM,
                                    crate::settings::FOLLOW_SYSTEM,
                                    "Omarchy follows your desktop theme",
                                    &[],
                                    cx,
                                )
                                .track_focus(&focus("switch")),
                            ),
                        )
                        .child(
                            div()
                                .w(px(200.))
                                .debug_selector(selector("field"))
                                .child(Input::new(&field)),
                        )
                },
            ))
    }
}

/// The pointer and focus states a control's resting edge is read in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EdgeState {
    Resting,
    Hovered,
    Pressed,
    Focused,
}

/// What a control painted, as [`painted_control`] reads it.
type PaintedControl = (
    gpui::Bounds<Pixels>,
    gpui::Bounds<Pixels>,
    Vec<PaintedEdge>,
    (Vec<Background>, Vec<Hsla>),
);

/// The largest filled quad the last frame painted inside `bounds` and
/// smaller than them: a switch row's track.
fn inner_fill(
    cx: &mut gpui::VisualTestContext,
    bounds: gpui::Bounds<Pixels>,
) -> Option<gpui::Bounds<Pixels>> {
    use gpui::{Bounds, point};
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let device = px(1. / scale);
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| !quad.background.is_transparent())
            .map(|quad| {
                let b = quad.bounds;
                Bounds::from_corners(
                    point(px(b.left().as_f32() / scale), px(b.top().as_f32() / scale)),
                    point(
                        px(b.right().as_f32() / scale),
                        px(b.bottom().as_f32() / scale),
                    ),
                )
            })
            .filter(|drawn| {
                drawn.left() >= bounds.left() - device
                    && drawn.top() >= bounds.top() - device
                    && drawn.right() <= bounds.right() + device
                    && drawn.bottom() <= bounds.bottom() + device
                    && drawn.size.width < bounds.size.width - device
            })
            .max_by(|a, b| {
                let area = |b: &Bounds<Pixels>| b.size.width.as_f32() * b.size.height.as_f32();
                area(a).total_cmp(&area(b))
            })
    })
}

/// What one frame painted for a control: its bounds, the frame its edge
/// outlines (its bounds, or a switch row's track), the bordered quads
/// inside its bounds, and its fills and the focus rings around that
/// frame (`painted_button`), with the pointer away, over it, pressing it
/// or away with the control focused.
fn painted_control(
    cx: &mut gpui::VisualTestContext,
    selector: &'static str,
    state: EdgeState,
    focus: &gpui::FocusHandle,
) -> PaintedControl {
    use gpui::{Modifiers, MouseButton, point};

    let draw = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
    };
    draw(cx);
    let center = cx.debug_bounds(selector).expect(selector).center();
    let away = point(px(1.), px(1.));
    match state {
        EdgeState::Resting => cx.simulate_mouse_move(away, None, Modifiers::default()),
        EdgeState::Hovered => cx.simulate_mouse_move(center, None, Modifiers::default()),
        EdgeState::Pressed => {
            cx.simulate_mouse_move(center, None, Modifiers::default());
            cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        }
        EdgeState::Focused => {
            cx.simulate_mouse_move(away, None, Modifiers::default());
            cx.update(|window, cx| window.focus(focus, cx));
        }
    }
    draw(cx);
    let bounds = cx.debug_bounds(selector).expect(selector);
    let edges = painted_edges(cx, bounds);
    // A switch row's edge is its track's, and so is its ring.
    let frame = if selector.starts_with("switch") {
        inner_fill(cx, bounds).expect("a switch track")
    } else {
        bounds
    };
    let painted = painted_button(cx, frame);
    if state == EdgeState::Pressed {
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    }
    cx.simulate_mouse_move(away, None, Modifiers::default());
    cx.update(|window, cx| window.blur(cx));
    (bounds, frame, edges, painted)
}

/// The palettes the resting edge is drawn in: Midnight, Braden and, on
/// Linux, Omarchy's default, Tokyo Night.
fn resting_edge_palettes() -> Vec<(String, Palette)> {
    test_palettes()
        .into_iter()
        .filter(|(name, _)| ["Midnight", "Braden", "Omarchy tokyo-night"].contains(&name.as_str()))
        .collect()
}

/// More contrast hands the kit its resting edge. With it on, in Midnight,
/// Braden and Omarchy's Tokyo Night, the selected shared compact Button
/// (History's active mode toggle), a secondary Button (Fetch), Settings'
/// Save (a default Button, with its own border), an unchecked Settings
/// switch's track and a text field each paint a 1 px edge over their
/// bounds that reads 3:1 against the surface beneath, on the canvas,
/// panel, subtle and raised surfaces at rest, and on the panel hovered,
/// pressed and focused; the unselected compact Button, transparent at
/// rest, paints none in any state. Every control keeps its bounds and its
/// focus ring with it on and off, and off, the selected, secondary and
/// switch controls paint no edge and each frame is the one drawn before
/// More contrast was turned on. The switch's track is a fill, not an
/// edge: in every state it paints the fill it paints off, and the thumb
/// reads on it as it does off; filled with the adjusted `border`, it hid
/// the edge and the thumb fell from 10.3:1 to 4.8:1 on it (Midnight).
#[gpui::test]
fn more_contrast_edges_the_controls_that_rest_on_a_fill(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(RestingControls::new);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(gpui::size(px(1400.), px(600.)));
    let palettes = resting_edge_palettes();
    assert_eq!(
        palettes.len(),
        if cfg!(target_os = "linux") { 3 } else { 2 }
    );
    let mut failures = Vec::new();
    for (name, chosen) in palettes {
        let mut passes: Vec<Vec<(&str, &str, EdgeState, PaintedControl)>> = Vec::new();
        // The unchecked Switch's thumb in each pass, the kit's `switch_thumb`.
        let mut thumbs = Vec::new();
        for on in [false, true, false] {
            cx.update(|window, cx| {
                set_more_contrast(on, cx);
                chosen.apply(chosen.is_light(), Some(window), cx);
            });
            thumbs.push(cx.update(|_, cx| packed(Theme::global(cx).switch_thumb)));
            let mut drawn = Vec::new();
            for (surface, _) in more_contrast_edge_surfaces(chosen) {
                let states: &[EdgeState] = if surface == "panel" {
                    &[
                        EdgeState::Resting,
                        EdgeState::Hovered,
                        EdgeState::Pressed,
                        EdgeState::Focused,
                    ]
                } else {
                    &[EdgeState::Resting]
                };
                for kind in RESTING_CONTROLS {
                    let selector = disabled_selector(kind, surface);
                    let focus = view.read_with(cx, |view, _| view.focus[selector].clone());
                    for &state in states {
                        let painted = painted_control(cx, selector, state, &focus);
                        drawn.push((kind, surface, state, painted));
                    }
                }
            }
            passes.push(drawn);
        }
        let edge = chosen.with_more_contrast().resting_edge();
        for ((before, on), after) in passes[0].iter().zip(&passes[1]).zip(&passes[2]) {
            let (kind, surface, state, (bounds, frame, edges, painted)) = on;
            let at = format!("{name} {kind} on {surface} {state:?}");
            if before.3 != after.3 {
                failures.push(format!(
                    "{at}: off after on {:?}, before {:?}",
                    after.3, before.3
                ));
            }
            let (off_bounds, off_frame, off_edges, off_painted) = &before.3;
            if (bounds, frame) != (off_bounds, off_frame) {
                failures.push(format!(
                    "{at}: bounds {bounds:?} {frame:?}, off {off_bounds:?} {off_frame:?}"
                ));
            }
            if painted.1 != off_painted.1 {
                failures.push(format!(
                    "{at}: rings {:?}, off {:?}",
                    painted.1, off_painted.1
                ));
            }
            // A field shows its focus in its own border, read below.
            if *state == EdgeState::Focused && *kind != "field" && painted.1.is_empty() {
                failures.push(format!("{at}: draws no focus ring"));
            }
            // A track is a fill, not an edge: it rests and lifts as it
            // does off, and its thumb reads on it as it does off.
            if *kind == "switch" {
                let track = |fills: &[Background]| {
                    fills.last().and_then(|fill| fill.as_solid()).map(packed)
                };
                let (thumb, off_thumb) = (thumbs[1], thumbs[0]);
                match (track(&painted.0), track(&off_painted.0)) {
                    (Some(track), Some(off_track)) => {
                        let (ratio, off_ratio) =
                            (contrast(thumb, track), contrast(off_thumb, off_track));
                        if painted.0 != off_painted.0 || ratio < off_ratio {
                            failures.push(format!(
                                "{at}: track #{track:06x}, its thumb {ratio:.3}:1; off \
                                 #{off_track:06x}, {off_ratio:.3}:1"
                            ));
                        }
                    }
                    fills => failures.push(format!("{at}: track fills {fills:?}")),
                }
            }
            let kit_edged = matches!(*kind, "selected" | "secondary" | "switch");
            if *kind == "unselected" {
                if !edges.is_empty() {
                    failures.push(format!("{at}: paints {edges:?}"));
                }
                continue;
            }
            if kit_edged && !off_edges.is_empty() {
                failures.push(format!("{at}: off paints {off_edges:?}"));
            }
            let reading = edges.iter().find(|drawn| {
                drawn.one_px
                    && drawn
                        .beneath
                        .is_some_and(|beneath| contrast(drawn.color, beneath) >= MORE_CONTRAST_EDGE)
            });
            let Some(reading) = reading else {
                failures.push(format!("{at}: no 1 px edge reading 3:1 in {edges:?}"));
                continue;
            };
            // The kit's own layer is the palette's resting edge, over
            // the whole control or the switch's track.
            let over = |a: gpui::Bounds<Pixels>, b: gpui::Bounds<Pixels>| {
                [
                    (a.left(), b.left()),
                    (a.top(), b.top()),
                    (a.right(), b.right()),
                    (a.bottom(), b.bottom()),
                ]
                .into_iter()
                .all(|(a, b)| (a - b).abs() < px(0.5))
            };
            if kit_edged && (reading.color != edge || !over(reading.bounds, *frame)) {
                failures.push(format!(
                    "{at}: edge {reading:?}, not #{edge:06x} over {frame:?}"
                ));
            }
        }
    }
    cx.update(|window, cx| {
        set_more_contrast(false, cx);
        ThemeChoice::Midnight.apply(Some(window), cx);
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A ```diff fence in Markdown source draws its file headers and context lines in `text`
/// and its hunk, removed and added lines in the fitted `hunk`, `removed` and `added` roles,
/// in every built-in and Omarchy palette, each at 4.5:1 or more on the canvas and the panel.
/// Markdown without a diff fence, another language injected, draws exactly as before: no
/// style it takes depends on the diff fields.
#[test]
fn a_diff_fence_in_markdown_draws_the_patch_colours() {
    use gpui_kit::{
        combine_highlights,
        component::{Rope, highlighter::SyntaxHighlighter},
    };
    let fence = "--- a/notes.txt\n+++ b/notes.txt\n@@ -1,3 +1,3 @@ intro\n kept line\n-old line\n+new line\n";
    let document = format!("# Notes\n\nThe change:\n\n```diff\n{fence}```\n");
    let without =
        "# Notes\n\nSome `code` and **bold**.\n\n```rust\nfn main() { let s = \"x\"; }\n```\n";
    let styles = |text: &str, theme: &gpui_kit::component::highlighter::HighlightTheme| {
        let mut highlighter = SyntaxHighlighter::new("markdown");
        highlighter.update(None, &Rope::from(text), None);
        combine_highlights(Vec::new(), highlighter.styles(&(0..text.len()), theme))
            .collect::<Vec<_>>()
    };
    for (name, palette) in test_palettes() {
        let theme = palette.configured_theme(palette.is_light()).highlight_theme;
        let roles = palette.syntax_roles(None);
        let drawn = styles(&document, &theme);
        let mut start = document.find("```diff\n").unwrap() + "```diff\n".len();
        for line in fence.split_inclusive('\n') {
            let range = start..start + line.len() - 1;
            start += line.len();
            let (role, expected) =
                if line.starts_with("---") || line.starts_with("+++") || line.starts_with(' ') {
                    ("text", roles.text)
                } else if line.starts_with("@@") {
                    ("hunk", roles.function)
                } else if line.starts_with('-') {
                    ("removed", roles.removed)
                } else {
                    ("added", roles.string)
                };
            let colors: Vec<_> = drawn
                .iter()
                .filter(|(segment, _)| segment.start < range.end && segment.end > range.start)
                .map(|(_, style)| style.color)
                .collect();
            assert!(
                !colors.is_empty()
                    && colors
                        .iter()
                        .all(|color| *color == Some(rgb(expected).into())),
                "{name}: {line:?} draws {colors:?}, not its {role} color #{expected:06x}"
            );
            for surface in [palette.canvas, palette.panel] {
                let ratio = custom::contrast(expected, surface);
                assert!(
                    ratio >= 4.5,
                    "{name}: {role} #{expected:06x} reads {ratio:.2}:1 on #{surface:06x}"
                );
            }
        }
        let mut without_diff = (*theme).clone();
        let syntax = &mut without_diff.style.syntax;
        (
            syntax.diff_header,
            syntax.diff_hunk,
            syntax.diff_minus,
            syntax.diff_plus,
        ) = (None, None, None, None);
        assert_eq!(
            styles(without, &theme),
            styles(without, &without_diff),
            "{name}: Markdown without a diff fence takes a diff style"
        );
    }
}

/// A complete highlight, `update` without a timeout, keeps every layer it injects however
/// long one takes to parse.
#[test]
fn a_complete_markdown_highlight_keeps_inline_styles_however_long_they_parse() {
    use gpui_kit::{
        FontWeight,
        component::{Rope, highlighter::SyntaxHighlighter},
    };
    let document = format!(
        "{}The last **word**.\n",
        "Some `code` and **bold** text.\n".repeat(16_000)
    );
    let mut highlighter = SyntaxHighlighter::new("markdown");
    assert!(highlighter.update(None, &Rope::from(document.as_str()), None));
    let palette = ThemeChoice::Midnight.palette();
    let theme = palette.configured_theme(palette.is_light()).highlight_theme;
    let start = document.rfind("**word**").unwrap();
    let styles = highlighter.styles(&(start..start + "**word**".len()), theme.as_ref());
    assert!(
        styles
            .iter()
            .all(|(_, style)| style.font_weight == Some(FontWeight::BOLD)),
        "the last bold run draws {styles:?}"
    );
}
