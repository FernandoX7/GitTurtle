//! Bounded tabular (CSV/TSV) and structured (JSON/TOML/YAML) preview models
//! and presentation helpers. Literal Git patches and staging stay separate.

use gpui_kit::{
    AnyElement, Div, FocusHandle, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Role, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, div,
    point, px, rgb,
};

use crate::appearance;

pub use gitturtle_worker::structured_view::TabularComparison;

/// Maximum rows drawn per side inside the inline table grid; remaining rows
/// remain accessible in Source/Diff tabs without UI-thread work.
const MAX_RENDERED_TABLE_ROWS: usize = 200;
const MAX_RENDERED_TABLE_COLS: usize = 24;

pub fn render_tabular(
    comparison: &TabularComparison,
    quick_source: bool,
    colors: gitturtle_theme::Palette,
    focus: &FocusHandle,
    scroll: &ScrollHandle,
    ring: Option<Div>,
) -> AnyElement {
    let active = comparison.new.as_ref().or(comparison.old.as_ref());
    let Some(table) = active else {
        return div()
            .p_4()
            .text_color(rgb(colors.muted))
            .child("No tabular rows available.")
            .into_any_element();
    };
    let cols = table.column_count.min(MAX_RENDERED_TABLE_COLS);
    let shown_rows = table.rows.len().min(MAX_RENDERED_TABLE_ROWS);
    let kind = if table.delimiter == '\t' {
        "TSV"
    } else {
        "CSV"
    };
    let side_label = if quick_source {
        "Source"
    } else if comparison.new.is_some() {
        "After"
    } else {
        "Before"
    };
    let mut summary = format!(
        "{side_label} · {kind} · {} · {}",
        crate::counted(table.total_rows, "row", "rows"),
        crate::counted(table.column_count, "column", "columns")
    );
    if table.is_truncated() || table.rows.len() > shown_rows || table.column_count > cols {
        summary.push_str(&format!(
            " (showing first {} × {}; use Diff/Source for full file)",
            crate::counted(shown_rows, "row", "rows"),
            crate::counted(cols, "column", "columns")
        ));
    }

    let header_row = div()
        .flex()
        .border_b_1()
        .border_color(rgb(colors.border))
        .bg(rgb(colors.subtle))
        .children((0..cols).map(|col| {
            let text = table.headers.get(col).map(String::as_str).unwrap_or("");
            div()
                .w(appearance::ui_size(140.))
                .flex_shrink_0()
                .px_2()
                .py_1()
                .border_r_1()
                .border_color(rgb(colors.border))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(appearance::code_text())
                .text_color(rgb(colors.text))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(SharedString::from(text.to_owned()))
        }));

    let body_rows = table
        .rows
        .iter()
        .take(shown_rows)
        .enumerate()
        .map(|(r, row)| {
            let row_bg = if r % 2 == 1 {
                colors.subtle
            } else {
                colors.canvas
            };
            div()
                .flex()
                .border_b_1()
                .border_color(rgb(colors.border))
                .bg(rgb(row_bg))
                .children((0..cols).map(|col| {
                    let text = row.get(col).map(String::as_str).unwrap_or("");
                    div()
                        .w(appearance::ui_size(140.))
                        .flex_shrink_0()
                        .px_2()
                        .py_1()
                        .border_r_1()
                        .border_color(rgb(colors.border))
                        .text_size(appearance::code_text())
                        .text_color(rgb(colors.text))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(SharedString::from(text.to_owned()))
                }))
        });

    let key_scroll = scroll.clone();
    let click_focus = focus.clone();
    let region_label = format!("Tabular preview: {summary}");
    div()
        .id("tabular-preview")
        .role(Role::Region)
        .aria_label(region_label)
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .bg(rgb(colors.canvas))
        .track_focus(focus)
        .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
            click_focus.focus(window, cx);
        })
        .on_key_down(move |event: &KeyDownEvent, _, cx| {
            let step = px(48.);
            let page = px(280.);
            let current = key_scroll.offset();
            let next = match event.keystroke.key.as_str() {
                "down" => Some(point(current.x, current.y - step)),
                "up" => Some(point(current.x, (current.y + step).min(px(0.)))),
                "pagedown" => Some(point(current.x, current.y - page)),
                "pageup" => Some(point(current.x, (current.y + page).min(px(0.)))),
                "home" => Some(point(px(0.), px(0.))),
                "right" => Some(point(current.x - step, current.y)),
                "left" => Some(point((current.x + step).min(px(0.)), current.y)),
                _ => None,
            };
            if let Some(offset) = next {
                cx.stop_propagation();
                key_scroll.set_offset(offset);
            }
        })
        .child(
            div()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(rgb(colors.border))
                .text_size(appearance::ui_text(12.))
                .text_color(rgb(colors.muted))
                .child(summary),
        )
        .child(
            div()
                .id("tabular-preview-scroll")
                .flex_1()
                .min_h_0()
                .overflow_scroll()
                .track_scroll(scroll)
                .child(
                    div()
                        .min_w(appearance::ui_size(140.) * cols as f32)
                        .flex()
                        .flex_col()
                        .child(header_row)
                        .children(body_rows),
                ),
        )
        .children(ring)
        .into_any_element()
}
