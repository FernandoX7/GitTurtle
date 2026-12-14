use crate::appearance::custom::contrast;
#[cfg(test)]
pub(super) use crate::appearance::custom::{CustomTheme, TokenKind, channel_distance, luminance};
use crate::appearance::*;
#[cfg(test)]
pub(super) use gpui_kit as gpui;
#[cfg(not(test))]
use gpui_kit::{Hsla, component::Theme};
#[cfg(test)]
pub(super) use gpui_kit::{
    component::{
        FocusRing, Theme,
        button::{ButtonCustomVariant, ButtonVariant},
    },
    *,
};

#[cfg(test)]
mod buttons_and_contrast;
#[cfg(test)]
mod dialog_backdrop_and_edges;
#[cfg(test)]
mod diff_tints_and_controls;
#[cfg(test)]
mod syntax_and_palettes;

/// `#rrggbbaa`, as the kit serializes a color, as `0xrrggbb`.
fn serialized(color: &serde_json::Value) -> u32 {
    let digits = color.as_str().expect("a serialized color");
    u32::from_str_radix(&digits[1..7], 16).expect("hex digits")
}

/// Every color the source and patch editors draw text in under a configured theme, by
/// syntax field in the toolkit's theme format: each field's color, and the editor
/// foreground, which a capture without a syntax color and unstyled text take. `None` for a
/// field without a color.
fn editor_text_colors(theme: &Theme) -> Vec<(String, Option<u32>)> {
    let syntax =
        serde_json::to_value(&theme.highlight_theme.style.syntax).expect("serialize syntax");
    let mut colors = syntax
        .as_object()
        .expect("syntax object")
        .iter()
        .map(|(field, style)| {
            let color = style.get("color").filter(|color| !color.is_null());
            (field.clone(), color.map(serialized))
        })
        .collect::<Vec<_>>();
    colors.push((
        "editor foreground".into(),
        Some(serialized(
            &serde_json::to_value(theme.colors.foreground).expect("serialize foreground"),
        )),
    ));
    colors
}

/// Every syntax color the diff and source editors use, and the editor foreground, reads at
/// 4.5:1 on each background it is drawn on in each case's configured theme: the editor
/// background, where hunk header lines draw too, the active line, and the added and removed
/// line tints. Every field but emphasis has a color, so no capture falls back to the
/// toolkit's.
pub fn assert_syntax_colors_read(cases: impl IntoIterator<Item = (String, Palette, bool)>) {
    let mut below = Vec::new();
    let mut uncolored = Vec::new();
    let (mut palettes, mut measured) = (0, 0);
    for (name, palette, is_light) in cases {
        palettes += 1;
        let theme = palette.configured_theme(is_light);
        let style = &theme.highlight_theme.style;
        let background = |color: Option<Hsla>| {
            serialized(
                &serde_json::to_value(color.expect("a configured color")).expect("serialize color"),
            )
        };
        let backgrounds = [
            ("editor background", background(style.editor_background)),
            ("active line", background(style.editor_active_line)),
            ("added lines", palette.added_background),
            ("removed lines", palette.removed_background),
        ];
        for (token, color) in editor_text_colors(&theme) {
            // Emphasis keeps its italic or weight and takes the color around it.
            let Some(color) = color else {
                if !token.starts_with("emphasis") {
                    uncolored.push(format!("{name}: {token}"));
                }
                continue;
            };
            for (surface, background) in backgrounds {
                measured += 1;
                let ratio = contrast(color, background);
                if ratio < 4.5 {
                    below.push(format!(
                        "{name}: {token} #{color:06x} on {surface} #{background:06x} {ratio:.2}:1"
                    ));
                }
            }
        }
    }
    assert!(
        below.is_empty(),
        "{} of {measured} pairs below 4.5:1:\n{}",
        below.len(),
        below.join("\n")
    );
    assert_eq!(uncolored, Vec::<String>::new());
    // Forty-four colored fields and the editor foreground, on four backgrounds.
    assert_eq!(measured, palettes * 45 * 4);
}

/// Tuned tokens clear their rule by this much: the rules are computed on declared colors,
/// and small text at 1x renders about 0.2 lower (DESIGN.md, semantic palette ownership).
#[cfg(test)]
pub(super) const RASTERIZATION_MARGIN: f64 = 0.25;

/// A custom theme on Midnight whose secondary text, gutter numbers and
/// dividers sit close to its surfaces: 2.33:1, 1.81:1 and 1.15:1 off its
/// canvas.
#[cfg(test)]
pub(super) fn faint_custom_palette() -> Palette {
    let mut custom = CustomTheme::from_base(1, "Faint", ThemeChoice::Midnight);
    custom.palette.set(TokenKind::Muted, 0x4a5262);
    custom.palette.set(TokenKind::LineNumber, 0x3a4252);
    custom.palette.set(TokenKind::Border, 0x1b2230);
    custom.palette
}

/// Every palette the More contrast tests judge: `test_palettes` and
/// [`faint_custom_palette`].
#[cfg(test)]
pub(super) fn more_contrast_palettes() -> Vec<(String, Palette)> {
    let mut palettes = test_palettes();
    palettes.push(("custom Faint".into(), faint_custom_palette()));
    palettes
}

/// The surfaces More contrast reads secondary text and gutter numbers
/// on, by name, each with whether it is momentary: the six surfaces of
/// the readability rules, the raised surface and the added and removed
/// line tints, of which hover and the hovered selected row are momentary.
#[cfg(test)]
pub(super) fn more_contrast_text_surfaces(palette: Palette) -> [(&'static str, u32, bool); 9] {
    [
        ("canvas", palette.canvas, false),
        ("panel", palette.panel, false),
        ("subtle", palette.subtle, false),
        ("raised", palette.raised(), false),
        ("selected", palette.selected, false),
        ("added lines", palette.added_background, false),
        ("removed lines", palette.removed_background, false),
        ("hover", palette.hover, true),
        ("hovered selected row", palette.row_hover(true), true),
    ]
}

/// What More contrast holds secondary text and gutter numbers to on
/// `surface`: 7:1 where it rests and the text rule's 4.5:1 where it is
/// `momentary`, or as far as `text` itself reads there where that is
/// lower.
#[cfg(test)]
pub(super) fn more_contrast_text_floor(palette: Palette, surface: u32, momentary: bool) -> f64 {
    let floor = if momentary {
        LABEL_RULE
    } else {
        MORE_CONTRAST_TEXT
    };
    floor.min(contrast(palette.text, surface))
}

/// The most sRGB rounding leaves between a syntax role More contrast
/// stops at `text`'s lightness and that lightness, with margin: the
/// largest in every test palette is 0.0012.
#[cfg(test)]
pub(super) const AT_TEXT_LIGHTNESS: f64 = 0.002;

/// Whether `color` stands at `text`'s OKLab lightness, as a syntax role
/// whose fit stops there under More contrast does.
#[cfg(test)]
pub(super) fn at_text_lightness(color: u32, text: u32) -> bool {
    (oklab(color)[0] - oklab(text)[0]).abs() <= AT_TEXT_LIGHTNESS
}
