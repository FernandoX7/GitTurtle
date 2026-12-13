use super::*;
use core::prelude::v1::test;

/// An application that has applied no palette fits its editor highlights as applying the
/// default palette would, with More contrast off and on: fitted with no palette as chosen
/// under More contrast, the fallback drew no changed-word rule and kept the current match
/// and the word tints as drawn off (Midnight's current match #284943 where an application
/// draws #004836).
#[gpui::test]
fn unapplied_highlights_fit_as_the_default_palette_applies(cx: &mut gpui::TestAppContext) {
    cx.update(gpui::init);
    for more in [false, true] {
        let (fallback, applied) = cx.update(|cx| {
            if cx.has_global::<GlobalEditorHighlights>() {
                cx.remove_global::<GlobalEditorHighlights>();
                cx.remove_global::<GlobalPalette>();
            }
            set_more_contrast(more, cx);
            let fallback = editor_highlights(cx);
            ThemeChoice::default().apply(None, cx);
            (fallback, editor_highlights(cx))
        });
        assert_eq!(fallback, applied, "More contrast {more}");
        assert_eq!(fallback.added_rule.is_some(), more, "More contrast {more}");
    }
}

/// Hovering an enabled unchecked Switch visibly lifts its track in every
/// palette: at least 6 of 255 in one channel from its resting `border`.
#[test]
fn every_palette_lifts_a_hovered_switch_track() {
    for (name, palette) in test_palettes() {
        let (rest, hover) = (palette.border, palette.switch_hover());
        let step = [16, 8, 0]
            .map(|shift| ((rest >> shift) & 0xff).abs_diff((hover >> shift) & 0xff))
            .into_iter()
            .max()
            .unwrap();
        assert!(step >= 6, "{name}: #{rest:06x} hovers to #{hover:06x}");
    }
}

#[test]
fn parallel_test_applications_keep_their_own_text_geometry() {
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for (interface, code, desktop) in [(13, 12, 1.0f32), (18, 24, 1.5f32)] {
            let barrier = &barrier;
            scope.spawn(move || {
                store_text_sizes(interface, code);
                gitturtle_theme::store_desktop_text_scale(desktop);
                // Both applications have set their sizes before either
                // consumes geometry, exposing shared global storage reliably.
                barrier.wait();
                assert_eq!(ui_text(13.), px(f32::from(interface) * desktop));
                assert_eq!(code_text(), px(f32::from(code) * desktop));
            });
        }
    });
}

#[test]
fn desktop_text_scale_values_are_bounded_and_finite() {
    assert_eq!(desktop_text_scale_value(1.0), 1.0);
    assert_eq!(desktop_text_scale_value(1.25), 1.25);
    assert_eq!(desktop_text_scale_value(0.1), 0.5);
    assert_eq!(desktop_text_scale_value(12.0), 3.0);
    assert_eq!(desktop_text_scale_value(0.0), 1.0);
    assert_eq!(desktop_text_scale_value(-1.0), 1.0);
    assert_eq!(desktop_text_scale_value(f64::NAN), 1.0);
    assert_eq!(desktop_text_scale_value(f64::INFINITY), 1.0);
    // This test application begins with the default desktop factor.
    assert_eq!(desktop_text_scale(), 1.0);
}

#[test]
fn palettes_keep_text_and_diff_content_readable_in_each_theme() {
    for choice in ThemeChoice::ALL {
        let issues = choice.palette().readability_issues();
        assert!(
            issues.is_empty(),
            "{choice:?} breaks readability rules: {}",
            issues
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        );
    }
}

/// Text, every syntax color and the unified patch's diff colors read at 4.5:1 on each
/// highlight the editors draw behind them in each case's configured theme, and each
/// highlight stands [`HIGHLIGHT_DISTANCE`] (ΔEOK) from every line background it is drawn on:
/// the selection (the configured theme's text selection) and Find's other and current
/// matches on the editor background, the active line and both line tints; each word tint on
/// its own line tint, under text, the syntax colors but a diff file's removed lines
/// (`diff.minus`, [`SyntaxRoles::word_colors`]) and its diff color. Returns the cases
/// whose current Find match stands less than that distance from the other matches (its
/// accent underline still marks it).
pub(crate) fn assert_editor_highlights_read(
    cases: impl IntoIterator<Item = (String, Palette, bool)>,
) -> Vec<String> {
    let mut below = Vec::new();
    let mut close = Vec::new();
    let mut current_like_others = Vec::new();
    let mut palettes = 0;
    for (name, palette, is_light) in cases {
        palettes += 1;
        let theme = palette.configured_theme(is_light);
        let highlights = palette.editor_highlights();
        let selection = serialized(&serde_json::to_value(theme.colors.selection).unwrap());
        assert_eq!(selection, highlights.selection, "{name}: applied selection");
        // Rows and lists keep the palette's `selected`.
        let list_active = serialized(&serde_json::to_value(theme.colors.list_active).unwrap());
        assert_eq!(list_active, palette.selected, "{name}: list selection");
        let syntax = editor_text_colors(&theme)
            .into_iter()
            .filter_map(|(token, color)| color.map(|color| (token, color)))
            .collect::<Vec<_>>();
        let with = |extra: &[(&str, u32)]| {
            let mut drawn = syntax.clone();
            drawn.extend(
                extra
                    .iter()
                    .map(|&(token, color)| (token.to_owned(), color)),
            );
            drawn
        };
        let word = |extra: &[(&str, u32)]| {
            let mut drawn = with(extra);
            drawn.retain(|(token, _)| token != "diff.minus");
            drawn
        };
        let unified = with(&[
            ("unified added", palette.added),
            ("unified removed", palette.removed),
            ("unified hunk", palette.hunk),
        ]);
        let lines = [
            ("editor background", palette.canvas),
            ("active line", palette.panel),
            ("added lines", palette.added_background),
            ("removed lines", palette.removed_background),
        ];
        if oklab_distance(oklab(highlights.find_current), oklab(highlights.find_match))
            < HIGHLIGHT_DISTANCE
        {
            current_like_others.push(name.clone());
        }
        // Each highlight, its color, the colors drawn on it and the lines it sits on.
        type Case<'a> = (&'a str, u32, Vec<(String, u32)>, Vec<(&'a str, u32)>);
        let cases: [Case; 5] = [
            ("selection", selection, unified.clone(), lines.to_vec()),
            (
                "Find match",
                highlights.find_match,
                unified.clone(),
                lines.to_vec(),
            ),
            (
                "current Find match",
                highlights.find_current,
                unified,
                lines.to_vec(),
            ),
            (
                "added word tint",
                highlights.added_word,
                word(&[("unified added", palette.added)]),
                vec![lines[2]],
            ),
            (
                "removed word tint",
                highlights.removed_word,
                word(&[("unified removed", palette.removed)]),
                vec![lines[3]],
            ),
        ];
        for (highlight, background, drawn, lines) in cases {
            for (token, color) in drawn {
                let ratio = contrast(color, background);
                if ratio < 4.5 {
                    below.push(format!(
                        "{name}: {token} #{color:06x} on {highlight} #{background:06x} {ratio:.2}:1"
                    ));
                }
            }
            for (surface, line) in lines {
                let distance = oklab_distance(oklab(background), oklab(line));
                if distance < HIGHLIGHT_DISTANCE {
                    close.push(format!(
                        "{name}: {highlight} #{background:06x} on {surface} #{line:06x} ΔEOK {distance:.3}"
                    ));
                }
            }
        }
    }
    assert!(palettes > 0);
    assert!(
        below.is_empty(),
        "{} pairs below 4.5:1:\n{}",
        below.len(),
        below.join("\n")
    );
    assert!(
        close.is_empty(),
        "{} highlights within ΔEOK {HIGHLIGHT_DISTANCE} of their line:\n{}",
        close.len(),
        close.join("\n")
    );
    current_like_others
}

/// Every built-in, dark and light, and the faint-status custom theme below keep their syntax
/// readable on the editor highlights; `omarchy::palette::tests` measures the Omarchy
/// fixtures and arbitrary themes. On origin/main the selection and Find drew on `selected`,
/// where Alucard's `boolean` read at 3.83:1, and the word tints were a fixed mix, where
/// Dracula's `attribute` read at 2.59:1 on its added word tint.
#[test]
fn syntax_reads_on_every_editor_highlight() {
    let mut custom = CustomTheme::from_base(1, "Faint statuses", ThemeChoice::Porcelain);
    custom.palette.set(TokenKind::Renamed, 0x8b62c4);
    custom.palette.set(TokenKind::Modified, 0x9a6a1c);
    let like = assert_editor_highlights_read(
        ThemeChoice::ALL
            .into_iter()
            .map(|choice| (format!("{choice:?}"), choice.palette(), choice.is_light()))
            .chain([(custom.name.clone(), custom.palette, custom.is_light())]),
    );
    // Their accent underline marks the current match where its background cannot stand apart.
    assert_eq!(like, ["Sandstone"]);
}

/// The syntax colors of the twenty built-ins, and of a custom theme whose keyword and type
/// colors sit just above the 3:1 status rule it is held to, read on every editor
/// background; `omarchy::palette::tests` measures the Omarchy fixtures. On origin/main
/// these were the toolkit's default highlight theme's colors.
#[test]
fn syntax_colors_read_on_every_editor_background() {
    let mut custom = CustomTheme::from_base(1, "Faint statuses", ThemeChoice::Porcelain);
    custom.palette.set(TokenKind::Renamed, 0x8b62c4);
    custom.palette.set(TokenKind::Modified, 0x9a6a1c);
    assert_eq!(custom.palette.readability_issues(), Vec::new());
    assert_syntax_colors_read(
        ThemeChoice::ALL
            .into_iter()
            .map(|choice| (format!("{choice:?}"), choice.palette(), choice.is_light()))
            .chain([(custom.name.clone(), custom.palette, custom.is_light())]),
    );
}

/// Each syntax field draws in its role's palette color. Pinned on Tokyo Night with its
/// orange for `warning`, which Tokyo Night shares with `modified`: its nine role colors
/// are then distinct and each already reads on every editor background, so none is mixed
/// toward `text`.
#[test]
fn syntax_fields_take_their_palette_roles() {
    let mut custom = CustomTheme::from_base(1, "Tokyo orange", ThemeChoice::TokyoNight);
    custom.palette.set(TokenKind::Warning, 0xff9e64);
    let palette = custom.palette;
    assert_eq!(palette.readability_issues(), Vec::new());
    let roles: [(Option<u32>, &[&str]); 10] = [
        (Some(palette.renamed), &["keyword", "preproc"]),
        (
            Some(palette.added),
            &[
                "string",
                "string.escape",
                "string.regex",
                "string.special",
                "string.special.symbol",
                "text.literal",
                "text.code.span",
                "diff.plus",
            ],
        ),
        (Some(palette.removed), &["diff.minus"]),
        (Some(palette.warning), &["number", "boolean", "constant"]),
        (
            Some(palette.modified),
            &["type", "constructor", "enum", "variant"],
        ),
        (Some(palette.hunk), &["function", "diff.hunk"]),
        (
            Some(palette.accent),
            &[
                "tag",
                "tag.doctype",
                "attribute",
                "property",
                "link_text",
                "link_uri",
                "label",
                "title",
            ],
        ),
        (
            Some(palette.muted),
            &["comment", "comment_doc", "hint", "predictive"],
        ),
        (
            Some(palette.text),
            &[
                "variable",
                "variable.special",
                "embedded",
                "operator",
                "punctuation",
                "punctuation.bracket",
                "punctuation.delimiter",
                "punctuation.list_marker",
                "punctuation.special",
                "primary",
                "diff.context",
                "diff.header",
                "editor foreground",
            ],
        ),
        (None, &["emphasis", "emphasis.strong"]),
    ];
    let mut distinct = roles
        .iter()
        .filter_map(|(color, _)| *color)
        .collect::<Vec<_>>();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(distinct.len(), 9, "the role colors are distinct");

    let drawn = editor_text_colors(&palette.configured_theme(custom.is_light()));
    let mut wrong = Vec::new();
    for (field, color) in &drawn {
        let role = roles
            .iter()
            .find(|(_, fields)| fields.contains(&field.as_str()))
            .map(|&(role, _)| role);
        if role != Some(*color) {
            wrong.push(format!(
                "{field}: {}, wanted {}",
                color.map_or("none".into(), custom::format_hex),
                role.map_or("a role".into(), |role| role
                    .map_or("none".into(), custom::format_hex)),
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "fields off their roles:\n{}",
        wrong.join("\n")
    );
    // Every pinned field is a field the toolkit has.
    assert_eq!(
        drawn.len(),
        roles.iter().map(|(_, fields)| fields.len()).sum::<usize>()
    );
}

/// A custom theme whose `text` misses the text rule on one editor background draws all its
/// syntax in `text`, the color its readability warning names, rather than fitting each
/// role to a contrast `text` itself does not reach: Porcelain with a removed-line tint
/// `text` reads at 4.47:1 on.
#[test]
fn syntax_draws_in_text_where_text_misses_the_rule() {
    use custom::{ReadabilityBackground, ReadabilityForeground};
    let mut custom = CustomTheme::from_base(1, "Dim removals", ThemeChoice::Porcelain);
    custom.palette.set(TokenKind::RemovedBackground, 0xa88e98);
    let palette = custom.palette;
    let ratio = contrast(palette.text, palette.removed_background);
    assert!(
        (4.4..4.5).contains(&ratio),
        "text on removed lines {ratio:.3}:1"
    );
    assert!(palette.readability_issues().iter().any(|issue| {
        issue.foreground == ReadabilityForeground::Token(TokenKind::Text)
            && issue.background == ReadabilityBackground::Token(TokenKind::RemovedBackground)
    }));

    let drawn = editor_text_colors(&palette.configured_theme(custom.is_light()));
    let off_text = drawn
        .iter()
        .filter(|(field, color)| {
            let wanted = (!field.starts_with("emphasis")).then_some(palette.text);
            *color != wanted
        })
        .map(|(field, color)| format!("{field}: {:?}", color.map(custom::format_hex)))
        .collect::<Vec<_>>();
    assert!(
        off_text.is_empty(),
        "fields off text:\n{}",
        off_text.join("\n")
    );
    assert_eq!(drawn.len(), 47);
}

#[test]
fn warning_messages_stay_readable_on_the_subtle_surface() {
    for choice in ThemeChoice::ALL {
        let palette = choice.palette();
        let ratio = contrast(palette.warning, palette.subtle);
        assert!(ratio >= 4.5, "{choice:?} warning on subtle {ratio:.3}:1");
    }
    // The five built-ins that were below 4.5:1 before the rule existed.
    for choice in [
        ThemeChoice::KanagawaLotus,
        ThemeChoice::RosePineDawn,
        ThemeChoice::OneLight,
        ThemeChoice::SolarizedDark,
        ThemeChoice::SolarizedLight,
    ] {
        let palette = choice.palette();
        let ratio = contrast(palette.warning, palette.subtle);
        assert!(
            ratio >= 4.5 + RASTERIZATION_MARGIN,
            "{choice:?} warning on subtle {ratio:.3}:1"
        );
    }
}

/// Kanagawa Lotus joined on 2026-11-05: its `selected` stepped darker for
/// the hover rule, and its secondary text with it, from 4.52:1 to 4.82:1
/// on the hovered selected row, its text darkened to stay above it.
#[test]
fn tuned_secondary_text_keeps_its_margin_on_hovered_selected_rows() {
    for choice in [
        ThemeChoice::SolarizedDark,
        ThemeChoice::SolarizedLight,
        ThemeChoice::OneDark,
        ThemeChoice::OneLight,
        ThemeChoice::RosePine,
        ThemeChoice::RosePineDawn,
        ThemeChoice::Dracula,
        ThemeChoice::KanagawaLotus,
    ] {
        let palette = choice.palette();
        let ratio = contrast(palette.muted, palette.row_hover(true));
        assert!(
            ratio >= 4.5 + RASTERIZATION_MARGIN,
            "{choice:?} muted on the hovered selected row {ratio:.3}:1"
        );
    }
}

/// Secondary text never reads at a higher contrast than body text on the
/// same surface, in every built-in palette and, on Linux, every Omarchy
/// fixture, with More contrast off and on: on a row at rest (the canvas,
/// panel, subtle and raised surfaces), hovered, selected and hovered
/// while selected, and on the added and removed line tints, each as the
/// mode draws it. Contrast is measured in luminance, so a shade that
/// differs from `text` by hue still reads above it wherever it lies
/// further from the surface in luminance. Under More contrast, Kanagawa
/// Lotus's secondary text walked toward `text` in sRGB to `#504F59`,
/// darker than its text `#4F4F5F`, and read above it on every surface
/// (4.894:1 against 4.871:1 on the hovered selected row), as One Dark's
/// `#B0B5BD` did beside its text `#AEB5C2` by a thousandth.
#[test]
fn secondary_text_never_reads_above_body_text() {
    let mut failures = Vec::new();
    for (name, chosen) in test_palettes() {
        for (mode, palette) in [
            ("off", chosen),
            ("More contrast", chosen.with_more_contrast()),
        ] {
            for (state, surface) in [
                ("rest on canvas", palette.canvas),
                ("rest on panel", palette.panel),
                ("rest on subtle", palette.subtle),
                ("rest on raised", palette.raised()),
                ("hovered", palette.row_hover(false)),
                ("selected", palette.selected),
                ("hovered selected", palette.row_hover(true)),
                ("added lines", palette.added_background),
                ("removed lines", palette.removed_background),
            ] {
                let text = contrast(palette.text, surface);
                let muted = contrast(palette.muted, surface);
                if muted > text {
                    failures.push(format!(
                        "{name} ({mode}) muted #{:06x} {muted:.3}:1 above text #{:06x} \
                         {text:.3}:1 on {state} #{surface:06x}",
                        palette.muted, palette.text
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn palette_lightness_matches_each_built_in_choice() {
    for choice in ThemeChoice::ALL {
        assert_eq!(choice.is_light(), choice.palette().is_light(), "{choice:?}");
    }
}

#[test]
fn theme_switch_updates_resolved_component_backgrounds_with_foregrounds() {
    // Reuse one theme to cover dark/light and dark/dark switches. Component
    // buttons read token backgrounds but legacy foreground colors, so a
    // palette-only assertion cannot catch a stale white primary button.
    // A custom palette, built from a base with two edited tokens, takes the same path.
    let mut edited = ThemeChoice::Nord.palette();
    edited.set(custom::TokenKind::Accent, 0x1f6f5c);
    edited.set(custom::TokenKind::Removed, 0xff9aa2);
    let custom = custom::CustomTheme {
        id: 1,
        name: "Edited Nord".into(),
        base: ThemeChoice::Nord,
        palette: edited,
    };
    let cases = ThemeChoice::ALL
        .into_iter()
        .map(|choice| (format!("{choice:?}"), choice.palette(), choice.is_light()))
        .chain([(custom.name.clone(), custom.palette, custom.is_light())]);
    let mut theme = Theme::default();
    for (choice, palette, is_light) in cases {
        let roles = palette.syntax_roles(None);
        configure_palette(
            palette,
            is_light,
            false,
            palette,
            roles,
            EditorHighlights::fit(palette, roles, None),
            &mut theme,
        );
        let foreground: Hsla = rgb(palette.accent_foreground).into();
        assert_eq!(theme.colors.button_primary_foreground, foreground);
        for token in [
            theme.tokens.button_danger,
            theme.tokens.button_danger_hover,
            theme.tokens.button_danger_active,
        ] {
            let foreground = u32::from(theme.colors.button_danger_foreground.to_rgb()) >> 8;
            let background = u32::from(token.color.to_rgb()) >> 8;
            assert!(
                contrast(foreground, background) >= 4.5,
                "{choice} destructive action label must remain readable"
            );
            assert_eq!(token.background, Background::from(token.color));
        }
        for (token, expected) in [
            (theme.tokens.button_primary, palette.accent),
            (theme.tokens.button_primary_hover, palette.accent_hover),
            (theme.tokens.button_primary_active, palette.accent_active),
            (theme.tokens.button_secondary, palette.subtle),
            (theme.tokens.button_secondary_hover, palette.hover),
            (theme.tokens.button_secondary_active, palette.selected),
            (theme.tokens.list_active, palette.selected),
            (theme.tokens.popover, palette.raised()),
            (theme.tokens.scrollbar_thumb, palette.scrollbar_thumb()),
        ] {
            let color: Hsla = rgb(expected).into();
            assert_eq!(token.color, color, "{choice} resolved color");
            assert_eq!(
                token.background,
                Background::from(color),
                "{choice} renderable background"
            );
        }
    }
}

#[test]
fn appearance_choices_round_trip_and_unknown_choices_have_safe_defaults() {
    for choice in ThemeChoice::ALL {
        let encoded = serde_json::to_string(&choice).unwrap();
        assert_eq!(
            serde_json::from_str::<ThemeChoice>(&encoded).unwrap(),
            choice
        );
    }
    assert_eq!(
        serde_json::from_str::<ThemeChoice>("\"future-theme\"").unwrap(),
        ThemeChoice::Midnight
    );
    assert_eq!(
        serde_json::from_str::<Density>("\"future-density\"").unwrap(),
        Density::Comfortable
    );
    assert!(Density::Compact.history_row_height() < Density::Comfortable.history_row_height());
    assert!(Density::Compact.file_row_height() < Density::Comfortable.file_row_height());
}

#[test]
fn adapted_family_themes_keep_their_storage_names_labels_and_lightness() {
    assert_eq!(ThemeChoice::ALL.len(), 20);
    for (choice, stored, label, light) in [
        (
            ThemeChoice::SolarizedDark,
            "solarized_dark",
            "Solarized Dark",
            false,
        ),
        (
            ThemeChoice::SolarizedLight,
            "solarized_light",
            "Solarized Light",
            true,
        ),
        (ThemeChoice::OneDark, "one_dark", "One Dark", false),
        (ThemeChoice::OneLight, "one_light", "One Light", true),
        (ThemeChoice::RosePine, "rose_pine", "Rosé Pine", false),
        (
            ThemeChoice::RosePineDawn,
            "rose_pine_dawn",
            "Rosé Pine Dawn",
            true,
        ),
        (ThemeChoice::Dracula, "dracula", "Dracula", false),
        (ThemeChoice::Alucard, "alucard", "Alucard", true),
        (
            ThemeChoice::KanagawaWave,
            "kanagawa_wave",
            "Kanagawa Wave",
            false,
        ),
        (
            ThemeChoice::KanagawaLotus,
            "kanagawa_lotus",
            "Kanagawa Lotus",
            true,
        ),
    ] {
        assert!(ThemeChoice::ALL.contains(&choice));
        assert_eq!(serde_json::to_value(choice).unwrap(), stored);
        assert_eq!(
            serde_json::from_value::<ThemeChoice>(stored.into()).unwrap(),
            choice
        );
        assert_eq!(choice.label(), label);
        assert_eq!(choice.is_light(), light);
        // Two words around a middle dot, like "Deep slate · mint".
        let (surface, accent) = choice.description().split_once(" · ").unwrap();
        assert_eq!(surface.split(' ').count(), 2, "{choice:?}");
        assert_eq!(accent.split(' ').count(), 1, "{choice:?}");
    }
}

#[test]
fn saved_daylight_remains_braden_without_changing_its_storage_or_light_mapping() {
    let saved =
        r#"{"theme":"daylight","follow_system":false,"density":"compact","code_text_size":19}"#;
    let mut settings: gitturtle_prefs::preferences::AppSettings =
        serde_json::from_str(saved).unwrap();
    assert_eq!(
        settings.theme,
        custom::ThemeSelection::BuiltIn(ThemeChoice::Daylight)
    );
    assert_eq!(ThemeChoice::Daylight.label(), "Braden");
    assert_eq!(
        serde_json::to_value(&settings).unwrap()["theme"],
        "daylight"
    );
    assert_eq!(settings.density, Density::Compact);
    assert_eq!(settings.code_text_size, 19);
    let resolved = |settings: &gitturtle_prefs::preferences::AppSettings, appearance| {
        settings.resolved_theme(appearance, &[]).selection
    };
    let built_in = custom::ThemeSelection::BuiltIn;
    assert_eq!(resolved(&settings, false), built_in(ThemeChoice::Daylight));
    settings.follow_system = true;
    for light in [
        ThemeChoice::Daylight,
        ThemeChoice::Porcelain,
        ThemeChoice::Sandstone,
        ThemeChoice::SolarizedLight,
        ThemeChoice::OneLight,
        ThemeChoice::RosePineDawn,
        ThemeChoice::Alucard,
        ThemeChoice::KanagawaLotus,
    ] {
        settings.theme = built_in(light);
        assert_eq!(resolved(&settings, true), built_in(ThemeChoice::Daylight));
        assert_eq!(resolved(&settings, false), built_in(ThemeChoice::Midnight));
    }
}

/// The font that an element under [`CodeFont`] hands its descendants, and
/// so the font that the kit's editor and the diff gutter shape with
/// (`window.text_style().font()`), while the code family is `family`.
fn code_text_font(cx: &mut gpui::TestAppContext, family: &'static str) -> gpui_kit::Font {
    use gpui_kit::{Context, Font, IntoElement, ParentElement, Render, canvas, div};
    use std::{cell::RefCell, rc::Rc};

    struct Probe(Rc<RefCell<Option<Font>>>);
    impl Render for Probe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let seen = self.0.clone();
            div().code_font(cx).child(
                canvas(
                    move |_, window, _| *seen.borrow_mut() = Some(window.text_style().font()),
                    |_, _, _, _| {},
                )
                .w(px(1.))
                .h(px(1.)),
            )
        }
    }
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::global_mut(cx).mono_font_family = family.into();
    });
    let seen = Rc::new(RefCell::new(None));
    let probe = Probe(seen.clone());
    let (_, cx) = cx.add_window_view(move |_, _| probe);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    seen.borrow().clone().expect("the probe painted")
}

/// Code text draws what was typed: a desktop family shapes with its
/// ligatures off.
#[gpui::test]
fn code_text_shapes_the_code_family_without_ligatures(cx: &mut gpui::TestAppContext) {
    let font = code_text_font(cx, "Desktop Mono");
    assert_eq!(font.family, "Desktop Mono");
    assert_eq!(font.features.is_calt_enabled(), Some(false));
    assert!(font.features.tag_value_list().contains(&("liga".into(), 0)));
}

/// The bundled family has no ligatures to turn off, so its code text
/// shapes with no explicit feature, which is faster.
#[gpui::test]
fn code_text_in_the_bundled_family_shapes_without_features(cx: &mut gpui::TestAppContext) {
    let bundled = crate::desktop_text::BUNDLED_CODE_FAMILY;
    let font = code_text_font(cx, bundled);
    assert_eq!(font.family, bundled);
    assert!(font.features.tag_value_list().is_empty(), "{font:?}");
}

/// The most sRGB rounding moves a role's OKLab opponent coordinates off
/// its palette color's hue, or off the chroma sRGB holds at its
/// lightness, with margin: the largest in every test palette are 0.0014
/// off the hue and 0.0015 off the chroma.
const HUE_ROUNDING: f64 = 0.004;

/// How far `color`'s OKLab opponent coordinates stand from the ray of
/// `source`'s hue, and whether they lie on that ray rather than past
/// grey from it.
fn hue_stray(color: u32, source: u32) -> (f64, bool) {
    let ([_, a, b], [_, source_a, source_b]) = (oklab(color), oklab(source));
    let chroma = source_a.hypot(source_b);
    let (along_a, along_b) = (source_a / chroma, source_b / chroma);
    (
        (a * along_b - b * along_a).abs(),
        a * along_a + b * along_b > 0.,
    )
}

/// The roles More contrast fits in lightness, by name, each with the
/// palette color it draws from and its color in `roles`: every role but
/// comments, which follow secondary text, and `text`.
fn lightness_roles(palette: Palette, roles: SyntaxRoles) -> [(&'static str, u32, u32); 7] {
    [
        ("keyword", palette.renamed, roles.keyword),
        ("string", palette.added, roles.string),
        ("constant", palette.warning, roles.constant),
        ("type", palette.modified, roles.type_),
        ("function", palette.hunk, roles.function),
        ("markup", palette.accent, roles.markup),
        ("removed", palette.removed, roles.removed),
    ]
}

/// The backgrounds syntax is fitted on, by name: the editor background,
/// the active line and both line tints.
fn syntax_backgrounds(palette: Palette) -> [(&'static str, u32); 4] {
    [
        ("editor background", palette.canvas),
        ("active line", palette.panel),
        ("added lines", palette.added_background),
        ("removed lines", palette.removed_background),
    ]
}

/// Under More contrast every syntax role but comments, in every palette,
/// moves only in OKLab lightness, toward `text`'s side, keeping its
/// palette color's hue and chroma, or where sRGB cannot hold that chroma
/// at its lightness the most sRGB holds there, in that hue: it reads
/// 7:1, or as `text` reads where that is lower, on the editor
/// background, the active line and both line tints as More contrast
/// draws them, or stands at `text`'s lightness, and never moves past it.
/// A role whose palette color already reads there is that color, byte
/// for byte, as it is drawn off, and every role reads on each of those
/// backgrounds at least as the role drawn off reads there with More
/// contrast off. Mixed toward `text` in sRGB, the roles spent their
/// chroma and turned their hue, and where `text` reads under 7:1 ended
/// at `text` itself: Omarchy tokyo-night's keyword, function and markup
/// drew #a9b1d6, where they keep their hues at `text`'s lightness
/// (#bfa0f9, #8db2ff, #8db2ff). Unbound by `text`'s lightness, 29 roles
/// passed it by more than rounding, One Dark's keyword by 0.020.
#[test]
fn more_contrast_raises_syntax_in_lightness_keeping_its_hue() {
    let mut failures = Vec::new();
    let (mut kept, mut stopped) = (0, 0);
    for (name, chosen) in more_contrast_palettes() {
        let applied = chosen.with_more_contrast();
        let (off, on) = (
            chosen.syntax_roles(None),
            applied.syntax_roles(Some(chosen)),
        );
        let backgrounds = syntax_backgrounds(applied);
        let reads = |color: u32| {
            backgrounds.iter().all(|&(_, background)| {
                let floor = MORE_CONTRAST_TEXT.min(contrast(applied.text, background));
                contrast(color, background) >= floor
            })
        };
        let text = oklab(applied.text)[0];
        let toward = if luminance(applied.text) > luminance(applied.canvas) {
            1.
        } else {
            -1.
        };
        let drawn_off = lightness_roles(chosen, off).map(|(.., color)| color);
        for ((role, source, fitted), drawn_off) in
            lightness_roles(chosen, on).into_iter().zip(drawn_off)
        {
            let at = format!("{name} {role} #{fitted:06x}");
            for ((surface, background), (_, off_background)) in
                backgrounds.into_iter().zip(syntax_backgrounds(chosen))
            {
                let (is, was) = (
                    contrast(fitted, background),
                    contrast(drawn_off, off_background),
                );
                if is < was {
                    failures.push(format!(
                        "{at} on {surface} {is:.3}:1, #{drawn_off:06x} {was:.3}:1 off"
                    ));
                }
            }
            if reads(source) {
                kept += 1;
                if fitted != source || drawn_off != source {
                    failures.push(format!(
                        "{at} from #{source:06x}, which reads, #{drawn_off:06x} off"
                    ));
                }
                continue;
            }
            let [lightness, a, b] = oklab(fitted);
            let past = (lightness - text) * toward;
            if fitted != source && past > AT_TEXT_LIGHTNESS {
                failures.push(format!("{at} {past:.4} past text's lightness"));
            }
            if !reads(fitted) {
                stopped += 1;
                if past < -AT_TEXT_LIGHTNESS {
                    failures.push(format!(
                        "{at} short of its floor {:.4} before text's lightness",
                        -past
                    ));
                }
            }
            let [_, source_a, source_b] = oklab(source);
            if source_a.hypot(source_b) >= GREY_CHROMA {
                let (stray, along) = hue_stray(fitted, source);
                if stray > HUE_ROUNDING || !along {
                    failures.push(format!("{at} {stray:.4} off #{source:06x}'s hue"));
                }
            }
            let held = oklab(from_linear(linear_in_gamut([
                lightness, source_a, source_b,
            ])));
            let (chroma, held) = (a.hypot(b), held[1].hypot(held[2]));
            if (chroma - held).abs() > HUE_ROUNDING {
                failures.push(format!(
                    "{at} chroma {chroma:.4}, #{source:06x}'s held there {held:.4}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(
        kept > 0 && stopped > 0,
        "{kept} roles kept, {stopped} stopped at text's lightness"
    );
}

/// Tokyo Night with its added lines lightened until `text` reads 6.25:1
/// there: under More contrast a role reads as `text` reads on those
/// lines and 7:1 elsewhere, short of `text`'s lightness where it can.
/// Its string #9ece6a stops at #aadb76, 0.011 darker than `text`; held
/// to 7:1 on those lines too, it ran on to `text`'s lightness.
#[test]
fn a_role_reads_as_text_does_where_text_reads_under_seven() {
    let palette = Palette {
        added_background: 0x33463c,
        ..ThemeChoice::TokyoNight.palette()
    };
    let on_added = contrast(palette.text, palette.added_background);
    assert!(on_added < MORE_CONTRAST_TEXT, "text {on_added:.3}:1");
    let string = palette.syntax_roles(Some(palette)).string;
    for (surface, background) in syntax_backgrounds(palette) {
        let (ratio, floor) = (
            contrast(string, background),
            MORE_CONTRAST_TEXT.min(contrast(palette.text, background)),
        );
        assert!(
            ratio >= floor,
            "#{string:06x} on {surface} {ratio:.3}:1, needs {floor:.3}"
        );
    }
    let short = oklab(palette.text)[0] - oklab(string)[0];
    assert!(short > 0.005, "#{string:06x} {short:.4} short of text");
    let (stray, along) = hue_stray(string, palette.added);
    assert!(stray <= HUE_ROUNDING && along, "#{string:06x} {stray:.4}");
    assert_eq!(string, 0xaadb76);
}

/// Tokyo Night with its added lines lightened until `text` reads 7.05:1
/// there: its removed #f7768e reaches `text`'s lightness before 7:1 on
/// those lines, so it stops there, #ffb5bf in its own hue at 6.83:1,
/// never lighter than `text`; unbound, it passed `text` by 0.007 to
/// read 7:1.
#[test]
fn a_role_stops_at_text_lightness_where_that_comes_first() {
    let palette = Palette {
        added_background: 0x2c3e34,
        ..ThemeChoice::TokyoNight.palette()
    };
    let on_added = contrast(palette.text, palette.added_background);
    assert!(on_added >= MORE_CONTRAST_TEXT, "text {on_added:.3}:1");
    let removed = palette.syntax_roles(Some(palette)).removed;
    let ratio = contrast(removed, palette.added_background);
    assert!(ratio < MORE_CONTRAST_TEXT, "#{removed:06x} {ratio:.3}:1");
    assert!(
        at_text_lightness(removed, palette.text),
        "#{removed:06x} {:+.4} from text's lightness",
        oklab(removed)[0] - oklab(palette.text)[0]
    );
    let (stray, along) = hue_stray(removed, palette.removed);
    assert!(stray <= HUE_ROUNDING && along, "#{removed:06x} {stray:.4}");
    assert_eq!(removed, 0xffb5bf);
}

/// Tokyo Night with its added lines lightened until `text` reads 4.88:1
/// there: its removed #f7768e stopped at `text`'s lightness, #ffb5bf,
/// reads 4.73:1 on those lines, below the 4.77:1 the role drawn off,
/// #c2c7f1, reads there, so under More contrast it keeps the role drawn
/// off.
#[test]
fn a_role_that_would_read_worse_than_off_keeps_the_role_drawn_off() {
    let palette = Palette {
        added_background: 0x42564c,
        ..ThemeChoice::TokyoNight.palette()
    };
    let (off, on) = (
        palette.syntax_roles(None).removed,
        palette.syntax_roles(Some(palette)).removed,
    );
    let [_, a, b] = oklab(palette.removed);
    let stopped = from_linear(linear_in_gamut([oklab(palette.text)[0], a, b]));
    let line = palette.added_background;
    assert!(
        contrast(stopped, line) < contrast(off, line),
        "#{stopped:06x} {:.3}:1, #{off:06x} {:.3}:1 off",
        contrast(stopped, line),
        contrast(off, line)
    );
    assert_eq!(on, off, "#{on:06x}, #{off:06x} off");
    assert_ne!(on, palette.removed);
}

/// Tokyo Night with its added lines lightened until `text` reads 4.92:1
/// there, then moved darker under More contrast as a line a word cannot
/// leave moves, from #44554a to #405146: each role reads on the editor
/// background, the active line and both line tints at least as the role
/// drawn off reads there on the palette as chosen. Its removed #f7768e,
/// held only to the off fit on the moved line, stopped at `text`'s
/// lightness, #ffb5bf, 10.27:1 on the editor background, where the role
/// drawn off, #c3c6f0, reads 10.30:1, so it keeps that role.
#[test]
fn a_role_reads_as_the_role_drawn_off_on_the_palette_as_chosen() {
    let chosen = Palette {
        added_background: 0x44554a,
        ..ThemeChoice::TokyoNight.palette()
    };
    let adjusted = Palette {
        added_background: 0x405146,
        ..chosen
    };
    let (off, on) = (
        chosen.syntax_roles(None),
        adjusted.syntax_roles(Some(chosen)),
    );
    let drawn_off = lightness_roles(chosen, off).map(|(.., color)| color);
    for ((role, _, fitted), drawn_off) in lightness_roles(chosen, on).into_iter().zip(drawn_off) {
        for ((surface, background), (_, off_background)) in syntax_backgrounds(adjusted)
            .into_iter()
            .zip(syntax_backgrounds(chosen))
        {
            let (is, was) = (
                contrast(fitted, background),
                contrast(drawn_off, off_background),
            );
            assert!(
                is >= was,
                "{role} #{fitted:06x} on {surface} {is:.3}:1, #{drawn_off:06x} {was:.3}:1 off"
            );
        }
    }
    assert_eq!(on.removed, off.removed);
    assert_eq!(off.removed, 0xc3c6f0);
}

/// What an application left installed: the `Palette` global, its editor
/// highlights and labels, the kit's colors and editor style as its theme
/// format writes them, and the kit fields the palette sets beside them.
fn installed(
    cx: &App,
) -> (
    Palette,
    EditorHighlights,
    Labels,
    String,
    [Option<Hsla>; 10],
) {
    let theme = Theme::global(cx);
    let kit = serde_json::to_string(&(theme.colors, &theme.highlight_theme.style)).unwrap();
    let fields = [
        theme.popover_edge,
        theme.dialog_edge,
        theme.secondary_edge,
        theme.disabled_label,
        theme.disabled_edge,
        theme.switch_hover,
        theme.ghost_hover,
        theme.ghost_active,
        theme.resting_edge,
        theme.input_fill_base,
    ];
    let labels = cx.global::<GlobalLabels>().0;
    (palette(cx), editor_highlights(cx), labels, kit, fields)
}

/// A palette's label, syntax colors by field and disabled label strength.
type Fingerprint = (&'static str, &'static [(&'static str, u32)], f32);

/// What the off path drew before More contrast existed (51a32680), in two
/// palettes whose syntax the fitting moves, a dark and a light one: the
/// fitted syntax colors by field and the disabled label's strength. The
/// hover rule of 2026-11-05 darkened Kanagawa Lotus's text and secondary
/// text, so the light guard is Lotus's tokens before then
/// ([`lotus_before_the_hover_rule`]), which still draw what 51a32680
/// drew, and the shipped Lotus is pinned as it draws since.
const OFF_PATH_FINGERPRINT: [Fingerprint; 3] = [
    (
        "Solarized Dark",
        &[
            ("keyword", 0x949acd),
            ("constant", 0xbc9a29),
            ("function", 0x33aea6),
            ("tag", 0x5ca5d4),
            ("diff.minus", 0xda8785),
        ],
        0.625,
    ),
    (
        "Kanagawa Lotus",
        &[
            ("string", 0x4a5f41),
            ("constant", 0x834c0c),
            ("type", 0x6a5638),
            ("function", 0x455982),
            ("tag", 0x4e5875),
        ],
        0.703125,
    ),
    (
        LOTUS_BEFORE_THE_HOVER_RULE,
        &[
            ("string", 0x4b5e45),
            ("constant", 0x7f4e15),
            ("type", 0x63574d),
            ("function", 0x48597e),
            ("tag", 0x535870),
        ],
        0.71875,
    ),
];

const LOTUS_BEFORE_THE_HOVER_RULE: &str = "Kanagawa Lotus before the hover rule";

/// Kanagawa Lotus's tokens before the hover rule of 2026-11-05 stepped its
/// `selected` darker and, with it, its text, secondary text and modified.
fn lotus_before_the_hover_rule() -> Palette {
    Palette {
        selected: sources::kanagawa::lotus::LOTUS_BLUE_1,
        text: sources::kanagawa::lotus::LOTUS_INK_1,
        muted: 0x5a574d,
        modified: 0x936300,
        ..ThemeChoice::KanagawaLotus.palette()
    }
}

/// With More contrast off, `Palette::apply` installs the palette as it
/// is, in every palette: the palette, the editor highlights and small
/// labels fitted from it, and the kit fields `configure` sets from it;
/// and after More contrast was on, turning it off installs exactly that
/// again. `as_applied` is the palette, and `set_more_contrast` reports
/// only a change. Those comparisons run the same helpers `apply` does,
/// so they check that the off path is the palette's own path, not that
/// it draws what it drew before More contrast existed; for that,
/// [`OFF_PATH_FINGERPRINT`] pins two palettes' fitted syntax and
/// disabled label as the off path drew them then, one of them through
/// [`lotus_before_the_hover_rule`].
#[gpui::test]
fn without_more_contrast_every_palette_applies_as_it_is(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_kit::init);
    assert!(
        !cx.update(|cx| set_more_contrast(false, cx)),
        "off by default"
    );
    let mut pinned = 0;
    let palettes = more_contrast_palettes().into_iter().chain([(
        LOTUS_BEFORE_THE_HOVER_RULE.to_owned(),
        lotus_before_the_hover_rule(),
    )]);
    for (name, chosen) in palettes {
        let (before, drawn, dim) = cx.update(|cx| {
            chosen.apply(chosen.is_light(), None, cx);
            assert_eq!(chosen.as_applied(cx), chosen, "{name} as applied");
            let theme = Theme::global(cx);
            let dim = theme.disabled_label.map(|label| label.a);
            (installed(cx), editor_text_colors(theme), dim)
        });
        for (palette, fields, strength) in OFF_PATH_FINGERPRINT {
            if palette != name {
                continue;
            }
            pinned += 1;
            for &(field, color) in fields {
                let found = drawn.iter().find(|(drawn, _)| drawn.as_str() == field);
                assert_eq!(
                    found.and_then(|(_, color)| *color),
                    Some(color),
                    "{name} {field}"
                );
            }
            assert_eq!(dim, Some(strength), "{name} disabled label");
        }
        let expected = chosen.configured_theme(chosen.is_light());
        assert_eq!(before.0, chosen, "{name} palette");
        assert_eq!(before.1, chosen.editor_highlights(), "{name} highlights");
        assert_eq!(before.2, Labels::fit(chosen), "{name} labels");
        assert_eq!(
            before.4,
            [
                expected.popover_edge,
                expected.dialog_edge,
                expected.secondary_edge,
                expected.disabled_label,
                expected.disabled_edge,
                expected.switch_hover,
                expected.ghost_hover,
                expected.ghost_active,
                None,
                None,
            ],
            "{name} kit edges and fills"
        );
        let after = cx.update(|cx| {
            assert!(set_more_contrast(true, cx), "{name} turns it on");
            assert!(!set_more_contrast(true, cx), "{name} on again");
            chosen.apply(chosen.is_light(), None, cx);
            assert_ne!(installed(cx), before, "{name} adjusted");
            assert!(set_more_contrast(false, cx), "{name} turns it off");
            chosen.apply(chosen.is_light(), None, cx);
            installed(cx)
        });
        assert_eq!(after, before, "{name} after More contrast");
    }
    assert_eq!(pinned, OFF_PATH_FINGERPRINT.len(), "every pinned palette");
}
