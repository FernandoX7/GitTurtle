//! Image comparison toolbar, dual/overlay/wipe canvas, GIF playback controls,
//! and responsive caption layout over `gitturtle_preview_ui::image_compare`.

use crate::host::{
    ImageCompareHost, ImageCompareView, QUICK_SOURCE_FOCUS_PATH, checkerboard, node_path_probe,
};
use gitturtle_preview_ui::gif_playback;
pub use gitturtle_preview_ui::image_compare::*;
use gitturtle_preview_ui::types::ImageSide;
use gitturtle_ui::a11y::{self as native_accessibility};
use gitturtle_ui::appearance::{self, palette};
use gitturtle_ui::controls::{ICON_INSET, compact_control_label, note_compact_label};
use gitturtle_ui::copy_feedback;
use gitturtle_ui::image_lifetime;
use gitturtle_ui::in_frame;
use gitturtle_ui::menu::AppMenu as _;
use gitturtle_ui::text_layout::{COMPARE_FOOTER_HEIGHT, CompareFooter, LineKey};
use gpui_kit::component::Disableable as _;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{self, prelude::*, *};
use std::borrow::Cow;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

pub fn gif_context(
    images: &[Option<Arc<RenderImage>>; 2],
    sides: Option<[&ImageSide; 2]>,
) -> (
    gif_playback::SourceKey,
    u64,
    Option<Arc<gif_playback::Timeline>>,
) {
    let key = images
        .each_ref()
        .map(|image| image.as_ref().map(|image| image.id));
    let Some([old, new]) = sides else {
        return (key, 0, None);
    };
    let duration = [old, new]
        .iter()
        .filter_map(|side| side.animation.as_ref())
        .map(|animation| animation.duration_ms)
        .max()
        .unwrap_or(0);
    let timeline = new
        .animation
        .as_ref()
        .filter(|animation| animation.end_ms.len() > 1)
        .or_else(|| {
            old.animation
                .as_ref()
                .filter(|animation| animation.end_ms.len() > 1)
        })
        .cloned();
    (key, duration, timeline)
}

pub fn apply_motion_preferences(state: &mut State, cx: &App) {
    if cx.reduce_motion() {
        state.playback.pause(std::time::Instant::now());
    }
}

pub fn gif_step(
    state: &mut State,
    images: &[Option<Arc<RenderImage>>; 2],
    sides: Option<[&ImageSide; 2]>,
    next: bool,
) {
    let (key, duration, Some(timeline)) = gif_context(images, sides) else {
        return;
    };
    let position = state
        .playback
        .position(key, duration, std::time::Instant::now());
    let index = timeline.frame_at(position);
    let index = if next {
        (index + 1).min(timeline.end_ms.len() - 1)
    } else {
        index.saturating_sub(1)
    };
    let position = if index == 0 {
        0
    } else {
        timeline.end_ms[index - 1]
    };
    state.playback.seek(key, position);
}

pub fn image_geometry_of(sides: Option<[&ImageSide; 2]>) -> Geometry {
    let sides = match sides {
        Some([old, new]) => [old, new].map(|side| {
            side.image.as_ref().map(|image| {
                [
                    image.original_width,
                    image.original_height,
                    image.width,
                    image.height,
                ]
            })
        }),
        None => [None, None],
    };
    source_geometry(sides)
}

pub fn set_image_mode(state: &mut State, mode: Mode) {
    state.mode = mode;
    state.pan = [0.; 2];
    state.drag = None;
}

pub fn set_image_zoom(state: &mut State, zoom_slot: &mut f32, zoom: f32) {
    *zoom_slot = zoom;
    state.pan = [0.; 2];
}

pub fn pan_room_for(state: &State, zoom: f32, extent: [f32; 2]) -> [bool; 4] {
    let bounds = state.bounds;
    let (_, _, most) = layout(
        [f32::from(bounds.size.width), f32::from(bounds.size.height)],
        extent,
        zoom,
        state.pan,
    );
    pan_room(state.pan, most)
}

pub fn pan_by(state: &mut State, zoom: f32, extent: [f32; 2], delta: [f32; 2]) {
    let pan = state.pan;
    pan_image(state, zoom, extent, [pan[0] + delta[0], pan[1] + delta[1]]);
}

pub fn pan_image(state: &mut State, zoom: f32, extent: [f32; 2], requested: [f32; 2]) {
    let bounds = state.bounds;
    let (_, _, max) = layout(
        [f32::from(bounds.size.width), f32::from(bounds.size.height)],
        extent,
        zoom,
        requested,
    );
    state.pan = [
        requested[0].clamp(-max[0], 0.),
        requested[1].clamp(-max[1], 0.),
    ];
}

pub fn pinch_zoom_image(state: &mut State, zoom_slot: &mut f32, extent: [f32; 2], delta: f32) {
    if !delta.is_finite() || delta == 0. {
        return;
    }
    let bounds = state.bounds.size;
    let viewport = [f32::from(bounds.width), f32::from(bounds.height)];
    let fit = layout(viewport, extent, 0., state.pan).0;
    let fit_scale = if fit > 0. && fit.is_finite() {
        fit
    } else {
        1.0
    };
    let base_scale = if *zoom_slot > 0. {
        *zoom_slot
    } else {
        fit_scale
    };
    let min_zoom = fit_scale.clamp(0.05, 0.25);
    let factor = (1.0 + delta).clamp(0.5, 2.0);
    *zoom_slot = (base_scale * factor).clamp(min_zoom, 4.0);
    let pan = state.pan;
    pan_image(state, *zoom_slot, extent, pan);
}

fn gif_controls(
    view: &ImageCompareView<'_>,
    host: &Rc<dyn ImageCompareHost>,
    cx: &App,
) -> Option<AnyElement> {
    let (key, duration, timeline) = gif_context(view.images, Some([view.old, view.new]));
    timeline?;
    let p = palette(cx);
    let playing = !cx.reduce_motion() && view.state.playback.playing(key);
    let position = view
        .state
        .playback
        .position(key, duration, std::time::Instant::now());
    let mut labels = Vec::new();
    let mut truncated = false;
    let mut complete = None;
    for (index, side) in [view.old, view.new].iter().enumerate() {
        if let Some(animation) = &side.animation {
            labels.push(format!(
                "{} {}/{}",
                if view.quick_source {
                    "Frame"
                } else if index == 0 {
                    "Before"
                } else {
                    "After"
                },
                animation.frame_at(position) + 1,
                animation.end_ms.len()
            ));
            truncated |= animation.truncated;
            if animation.truncated && side.captured.is_some() {
                complete = complete.or(side.system_preview);
            }
        }
    }
    const SEGMENT: &str = "Playback is limited to the decoded segment (120 frames, 30 seconds, 16 million output pixels).";
    let note: SharedString = if cx.reduce_motion() {
        "Reduce Motion is enabled. Use First, Previous, and Next frame for static inspection."
            .into()
    } else if let (true, Some(offer)) = (truncated, complete) {
        // Only where the truncated side offers the action that shows it.
        format!("{SEGMENT} {}", offer.complete_animation()).into()
    } else if truncated {
        SEGMENT.into()
    } else if view.quick_source {
        "Frame controls pause playback for inspection.".into()
    } else {
        "Both versions share one clock; a shorter animation holds its final frame. Frame controls pause playback for inspection.".into()
    };
    let toggle_host = Rc::clone(host);
    let first_host = Rc::clone(host);
    let prev_host = Rc::clone(host);
    let next_host = Rc::clone(host);
    Some(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(p.border))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        gitturtle_ui::controls::button(
                            "gif-playback-toggle",
                            if playing { "Pause GIF" } else { "Play GIF" },
                            "",
                            playing,
                        )
                        .toggled(playing)
                        .disabled(cx.reduce_motion())
                        .on_click(move |_, _, cx| {
                            if cx.reduce_motion() {
                                return;
                            }
                            toggle_host.toggle_gif(cx);
                        }),
                    )
                    .child(
                        gitturtle_ui::controls::button("gif-first-frame", "First frame", "", false)
                            .on_click(move |_, _, cx| first_host.seek_gif_start(cx)),
                    )
                    .child(
                        gitturtle_ui::controls::button(
                            "gif-previous-frame",
                            "Previous frame",
                            "",
                            false,
                        )
                        .on_click(move |_, _, cx| prev_host.step_gif(false, cx)),
                    )
                    .child(
                        gitturtle_ui::controls::button("gif-next-frame", "Next frame", "", false)
                            .on_click(move |_, _, cx| next_host.step_gif(true, cx)),
                    )
                    .child(
                        div()
                            .text_size(appearance::ui_text(11.))
                            .text_color(rgb(p.muted))
                            .child(format!(
                                "{:.2} / {:.2} s · {}",
                                position as f64 / 1000.,
                                duration as f64 / 1000.,
                                labels.join(" · ")
                            )),
                    ),
            )
            .child(
                div()
                    .text_size(appearance::ui_text(10.))
                    .text_color(rgb(p.muted))
                    .debug_selector(|| "gif-playback-note".into())
                    .child(note),
            )
            .into_any_element(),
    )
}

/// The comparison in Compare's preview column, `width` wide in the frame
/// it is drawn, which its toolbar's groups fit, with Compare's `footer` at
/// its foot, where the footer gives way before the image's minimum, and
/// where the sides' open controls stand, in the captions or the toolbar.
pub fn render_image_comparison(
    view: ImageCompareView<'_>,
    host: Rc<dyn ImageCompareHost>,
    width: Pixels,
    footer: Option<CompareFooter>,
    window: &mut Window,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let source = view.quick_source;
    let state = view.state;
    let both = view.images.iter().all(Option::is_some);
    let geometry = image_geometry_of(Some([view.old, view.new]));
    let room = drawn_room(width, window);
    let scale = format!(
        "100% comparison scale equals {:.1}% of source pixels. Source and decoded dimensions are shown below.",
        geometry.source_scale * 100.
    );
    let mut copies = Vec::new();
    let names = if source {
        ["Source"; 2]
    } else {
        ["Before", "After"]
    };
    let opener = gitturtle_preview_ui::system_preview::Opener::new(
        host.preview_host(cx),
        view.preview_showing,
    );
    let mut offers: [Option<(
        gitturtle_preview_ui::system_preview::Target,
        gitturtle_preview_ui::system_preview::Offer,
    )>; 2] = [None, None];
    let mut answers: [Option<gitturtle_preview_ui::system_preview::Answer>; 2] = [None, None];
    for (index, side) in [view.old, view.new].into_iter().enumerate() {
        let label = if index == 0 { "Before" } else { "After" };
        let side_path = view.side_paths[index];
        if let Some(literal) = side.literal_source.clone() {
            let mark = copy_feedback::Mark::new(("copy-image-source", index), side_path);
            let copy_mark = mark.clone();
            let (control, tooltip, copied) = literal_copy_words(side);
            copies.push(
                literal_source_copy(mark, names[index], control, tooltip, cx).on_click(
                    move |_, window, cx| {
                        copy_feedback::copy(
                            window,
                            cx,
                            Some(copy_mark.clone()),
                            &format!("{label} {copied}"),
                            literal.to_string(),
                        )
                    },
                ),
            );
        }
        if let (Some(bytes), Some(offer), false) =
            (&side.captured, side.system_preview, source && index == 0)
        {
            let label = names[index];
            let path = side_path.unwrap_or(Path::new("image.bin"));
            let target = opener.target(
                ("image-system-preview", index),
                label,
                bytes,
                path,
                "image",
                offer,
            );
            answers[index] = target.answered(cx);
            offers[index] = Some((target, offer));
        }
    }
    let caption_width = width / if source { 1. } else { 2. };
    let open = open_place(
        offers.iter().any(Option::is_some),
        (0..2)
            .filter(|&index| !source || index == 1)
            .map(|index| caption_room(index, caption_width, names[index], window)),
        window,
    );
    let open_icon = open_icon(window);
    let in_toolbar = open.is_some_and(|open| !open.inline);
    let focus = state
        .open_focus
        .get_or_init(|| [cx.focus_handle(), cx.focus_handle()]);
    let offers = [0, 1].map(|index| {
        offers[index]
            .take()
            .map(|(target, offer)| (target.tracking(&focus[index]), offer))
    });
    let opens = in_toolbar.then(|| {
        let count = offers.iter().flatten().count() as f32;
        on_device_pixel(
            open_icon * count + window.pixel_snap(window.rem_size() * 0.5) * (count - 1.),
            window,
        )
    });
    let mode_group = group_width(&MODES.map(|(_, name)| name), &MODE_GROUP, window);
    let modes_labelled = mode_group <= room;
    let mode_label = MODES
        .iter()
        .find(|(mode, _)| *mode == state.mode)
        .map_or("Side by side", |(_, name)| *name);
    let zoom_label: Cow<'static, str> = ZOOMS
        .iter()
        .find(|(zoom, _)| *zoom == view.zoom)
        .map(|(_, name)| Cow::Borrowed(*name))
        .unwrap_or_else(|| {
            if view.zoom > 0. {
                Cow::Owned(format!("{:.0}%", view.zoom * 100.))
            } else {
                Cow::Borrowed("Fit")
            }
        });
    let adjust_line = adjust_line(window);
    let widths = ToolbarWidths {
        room,
        gap: window.pixel_snap(window.rem_size() * 0.5),
        modes: (!source).then_some(mode_group),
        zooms: [
            group_width(&ZOOMS.map(|(_, name)| name), &ZOOM_GROUP, window),
            widest_menu(&ZOOM_MENU_WIDTH_LABELS, &WIDEST_ZOOM, window),
        ],
        pan: (!source).then(|| {
            [
                group_width(&PANS.map(|(_, arrow, _, _)| arrow), &PAN_ARROWS, window),
                menu_width("Pan", &PAN_MENU, window),
            ]
        }),
        opens,
        adjust: (!source && state.mode != Mode::SideBySide)
            .then(|| adjust_width(adjust_line, window)),
        scale: window.scale_factor(),
    };
    let forms = widths.forms(view.zoom > 0.);
    let inset = appearance::ui_size(ICON_INSET);
    let zoom_row = widths.zooms[1];
    let run = drawn_run(modes_labelled, widths.gap, zoom_row, window);
    let zooms_lead = forms.zooms_lead(source, run, room);
    let pan_room = pan_room_for(state, view.zoom, geometry.extent);
    #[cfg(any(test, feature = "test-support"))]
    PAN_ROOM.set(pan_room);
    let modes = if modes_labelled {
        let mut modes = div().debug_selector(|| "image-modes".into()).flex().gap_1();
        for (mode, label) in MODES {
            let mode_host = Rc::clone(&host);
            modes = modes.child(
                gitturtle_ui::controls::button(label, label, "", state.mode == mode)
                    .toggled(state.mode == mode)
                    .tooltip(mode_tooltip(mode))
                    .on_click(move |_, _, cx| mode_host.set_mode(mode, cx)),
            );
        }
        in_frame::probed(modes, "image-modes").into_any_element()
    } else {
        let current = state.mode;
        let label = mode_label;
        let menu_host = Rc::clone(&host);
        in_frame::probed(
            compact_control_label(
                gitturtle_ui::controls::button("image-mode-menu", label, "", false),
                "image-mode-menu",
                format!("Comparison mode: {label}"),
            ),
            "image-mode-menu",
        )
        .debug_selector(|| "image-mode-menu".into())
        .px(appearance::ui_size(ICON_INSET))
        .ml(-appearance::ui_size(ICON_INSET))
        .min_w(widest_menu(
            &MODES.map(|(_, name)| name),
            &MODE_MENU,
            window,
        ))
        .dropdown_caret(true)
        .tooltip(format!("Comparison mode · {}", mode_tooltip(current)))
        .app_menu(move |menu, _, _| {
            MODES.iter().fold(menu, |menu, &(mode, name)| {
                let item_host = Rc::clone(&menu_host);
                menu.item(PopupMenuItem::new(name).checked(mode == current).on_click(
                    move |_, _, cx| {
                        item_host.set_mode(mode, cx);
                    },
                ))
            })
        })
        .into_any_element()
    };
    let zooms = if forms.zooms_labelled {
        let mut zooms = div().debug_selector(|| "image-zooms".into()).flex().gap_1();
        for (zoom, label) in ZOOMS {
            let zoom_host = Rc::clone(&host);
            zooms = zooms.child(
                gitturtle_ui::controls::button(label, label, "", view.zoom == zoom)
                    .toggled(view.zoom == zoom)
                    .tooltip(scale.clone())
                    .on_click(move |_, _, cx| zoom_host.set_zoom(zoom, cx)),
            );
        }
        in_frame::probed(zooms, "image-zooms").into_any_element()
    } else {
        let current = view.zoom;
        let label = zoom_label.as_ref();
        let pans = forms.pan == Some(Pan::InZoomMenu);
        let menu_host = Rc::clone(&host);
        in_frame::probed(
            compact_control_label(
                gitturtle_ui::controls::button("image-zoom-menu", label, "", false),
                "image-zoom-menu",
                if pans {
                    format!("Zoom and pan: {label}")
                } else {
                    format!("Zoom: {label}")
                },
            ),
            "image-zoom-menu",
        )
        .debug_selector(|| "image-zoom-menu".into())
        .px(inset)
        .when(zooms_lead, |menu| menu.ml(-inset))
        .min_w(widest_menu(&ZOOM_MENU_WIDTH_LABELS, &WIDEST_ZOOM, window))
        .dropdown_caret(true)
        .tooltip(if pans {
            format!("Zoom and pan · {scale}")
        } else {
            format!("Zoom · {scale}")
        })
        .app_menu(move |menu, _, _| {
            let menu = ZOOMS.iter().fold(menu, |menu, &(zoom, name)| {
                let item_host = Rc::clone(&menu_host);
                menu.item(PopupMenuItem::new(name).checked(zoom == current).on_click(
                    move |_, _, cx| {
                        item_host.set_zoom(zoom, cx);
                    },
                ))
            });
            if pans {
                pan_items(menu.separator(), Rc::clone(&menu_host), pan_room)
            } else {
                menu
            }
        })
        .into_any_element()
    };
    let pan = match forms.pan {
        Some(Pan::Arrows) => {
            let arrows = PANS.iter().zip(&pan_room).fold(
                div()
                    .debug_selector(|| "image-pan-arrows".into())
                    .flex()
                    .items_center()
                    .gap_1(),
                |arrows, (&(id, arrow, name, delta), &room)| {
                    let pan_host = Rc::clone(&host);
                    arrows.child(
                        gitturtle_ui::controls::button(id, arrow, "", false)
                            .debug_selector(move || id.into())
                            .accessibility_label(name)
                            .tooltip(name)
                            .disabled(!room)
                            .on_click(move |_, _, cx| pan_host.pan_by(delta, cx)),
                    )
                },
            );
            Some(in_frame::probed(arrows, "image-pan-arrows").into_any_element())
        }
        Some(Pan::Menu) => {
            let menu_host = Rc::clone(&host);
            Some(
                in_frame::probed(
                    compact_control_label(
                        gitturtle_ui::controls::button("image-pan-menu", "Pan", "", false),
                        "image-pan-menu",
                        "Pan",
                    ),
                    "image-pan-menu",
                )
                .debug_selector(|| "image-pan-menu".into())
                .px(appearance::ui_size(ICON_INSET))
                .dropdown_caret(true)
                .tooltip("Pan · Move the zoomed images left, right, up or down")
                .app_menu(move |menu, _, _| pan_items(menu, Rc::clone(&menu_host), pan_room))
                .into_any_element(),
            )
        }
        Some(Pan::InZoomMenu) | None => None,
    };
    let zoom_group = div()
        .flex()
        .items_center()
        .gap_2()
        .when(zooms_lead, |group| group.min_w(zoom_row))
        .child(zooms)
        .children(pan);
    let adjust_labelled = adjust_width(adjust_line, window) <= room;
    let mut adjust = div()
        .debug_selector(|| "image-adjust".into())
        .ml_auto()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1();
    if state.mode != Mode::SideBySide {
        let label = if state.mode == Mode::Wipe {
            "Before width"
        } else {
            "After opacity"
        };
        let value = format!("{:.0}%", state.amount * 100.);
        let whole = format!("{label} · {value}");
        let (shown, widest) = if adjust_labelled {
            (whole.clone(), adjust_line[0])
        } else {
            (value, adjust_line[1])
        };
        let read = whole.clone();
        adjust = adjust.child(native_accessibility::static_text(
            div()
                .id("image-adjust-line")
                .debug_selector(|| "image-adjust-line".into())
                .min_w(widest)
                .text_size(appearance::ui_text(11.))
                .text_color(rgb(p.muted))
                .when(!adjust_labelled, |line| {
                    line.tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(whole.clone()).build(window, cx)
                    })
                })
                .child(shown),
            read,
        ));
        for (id, label, delta) in [("image-less", "−", -0.1), ("image-more", "+", 0.1)] {
            let step_host = Rc::clone(&host);
            let next_amount = (state.amount + delta).clamp(0., 1.);
            adjust = adjust.child(
                gitturtle_ui::controls::button(id, label, "", false)
                    .accessibility_label(format!(
                        "{} {} · {:.0} percent",
                        if delta < 0. { "Decrease" } else { "Increase" },
                        if state.mode == Mode::Wipe {
                            "Before width"
                        } else {
                            "After opacity"
                        },
                        state.amount * 100.
                    ))
                    .disabled(
                        !both
                            || (delta < 0. && state.amount <= 0.)
                            || (delta > 0. && state.amount >= 1.),
                    )
                    .on_click(move |_, _, cx| step_host.set_amount(next_amount, cx)),
            );
        }
        let center_host = Rc::clone(&host);
        adjust = adjust.child(
            gitturtle_ui::controls::button("image-center", "50:50", "", false)
                .disabled(!both)
                .on_click(move |_, _, cx| center_host.set_amount(0.5, cx)),
        );
    }
    let animation_label = if view.old.animation.is_some() || view.new.animation.is_some() {
        "GIF frame preview"
    } else {
        "First image/frame"
    };
    let scale_notice = if source {
        format!(
            "{animation_label} · 100% = {:.1}% of source size",
            geometry.source_scale * 100.
        )
    } else {
        format!(
            "{animation_label} · 100% = {:.1}% of source size · Both versions share the same scale",
            geometry.source_scale * 100.
        )
    };
    let guidance = if source {
        "Source image · Drag or scroll to pan · Use the zoom controls for keyboard adjustment"
    } else if !both {
        "An absent or unavailable side stays empty. The available image is shown at full opacity."
    } else if state.mode == Mode::Wipe {
        "Drag the divider · Before on the left, After on the right · Tab to controls for keyboard adjustment"
    } else {
        "Linked zoom and pan · Drag or scroll to move · Equal source coordinates stay aligned"
    };
    let details = [0, 1].map(|index| side_details(index, [view.old, view.new][index]));
    let shorts = [0, 1].map(|index| absent_short(index, [view.old, view.new][index]));
    let own_room = source || state.mode == Mode::SideBySide;
    let drawn = move |index: usize| !source || index == 1;
    let kinds = [view.old, view.new].map(|side| {
        if side.image.is_some() {
            Details::Dimensions
        } else if own_room {
            Details::InItsPlace
        } else {
            Details::Kept
        }
    });
    let stage_min = appearance::ui_size(STAGE_MIN);
    let open_group = in_toolbar.then(|| {
        div()
            .debug_selector(|| "image-open-controls".into())
            .ml_auto()
            .flex()
            .items_center()
            .gap_2()
            .children(
                offers
                    .iter()
                    .flatten()
                    .map(|(target, _)| target.toolbar_control(cx)),
            )
    });
    let controls = offers.map(|offered| {
        offered.filter(|_| !in_toolbar).map(|(target, offer)| {
            let form = offer.form(open.map_or(Pixels::ZERO, |open| open.room), window);
            (target, form)
        })
    });
    let band_size = appearance::ui_text(11.);
    let band_lines = BandLines {
        line: text_line(band_size, window),
        padding: window.rem_size() * 0.5,
    };
    let note_size = appearance::ui_text(10.);
    let note_line = window
        .text_style()
        .line_height
        .to_pixels(note_size.into(), window.rem_size());
    let note_pad = window.rem_size() * 0.5;
    let footer_room = footer
        .as_ref()
        .map(|_| window.pixel_snap(appearance::ui_size(COMPARE_FOOTER_HEIGHT)));
    let canvases: Vec<AnyElement> = if source {
        vec![image_canvas(&view, &host, Some(1), cx)]
    } else if state.mode == Mode::SideBySide {
        vec![
            image_canvas(&view, &host, Some(0), cx),
            image_canvas(&view, &host, Some(1), cx),
        ]
    } else {
        vec![image_canvas(&view, &host, None, cx)]
    };
    let pictured = [view.old, view.new].map(|side| side.image.is_some());
    let image_label = match (source, pictured) {
        (true, [_, true]) => Some("Source image"),
        (false, [true, true]) => Some("Before and After images"),
        (false, [true, false]) => Some("Before image"),
        (false, [false, true]) => Some("After image"),
        _ => None,
    };
    let details_label = if source {
        "Source details"
    } else {
        "Comparison details"
    };
    let caption_fit = state.caption_fit.get_or_init(Default::default).clone();
    let beneath = in_frame::in_frame(move |bounds, window, cx| {
        let width = bounds.size.width;
        let caption_width = width / if source { 1. } else { 2. };
        let band_room = caption_width - window.rem_size() * 1.5;
        let caption_text = caption_width - window.rem_size() * 1.5;
        let caption_size = appearance::ui_text(11.);
        let inputs = CaptionInputs {
            line: LineKey::current(window),
            scale: window.scale_factor().to_bits(),
            width,
            names,
            details: &details,
            shorts,
            kinds,
            source,
            controls: controls
                .each_ref()
                .map(|control| control.as_ref().map(|(_, form)| *form)),
            briefs: answers
                .each_ref()
                .map(|answer| answer.as_ref().map(|answer| answer.brief())),
        };
        let cached = caption_fit
            .borrow()
            .as_ref()
            .filter(|(measured, _)| inputs.matches(measured))
            .map(|(_, fit)| Rc::clone(fit));
        let measured = cached.unwrap_or_else(|| {
            #[cfg(any(test, feature = "test-support"))]
            CAPTION_FITS.set(CAPTION_FITS.get() + 1);
            let natural = answers.each_ref().map(|answer| {
                answer.as_ref().map_or(0, |answer| {
                    wrapped_lines(answer.brief(), band_size, band_room, window).min(64)
                })
            });
            let kept_lines = [0, 1].map(|i| {
                shorts[i]
                    .filter(|_| kinds[i] == Details::Kept)
                    .map(|short| {
                        let joined = one_line(&details[i]);
                        if wrapped_lines(&joined, caption_size, caption_text, window) > 1 {
                            short.to_owned()
                        } else {
                            joined
                        }
                    })
            });
            let kept_wraps = [0, 1].map(|i| {
                kinds[i] == Details::Kept
                    && match &kept_lines[i] {
                        Some(line) => *line != one_line(&details[i]),
                        None => {
                            wrapped_lines(one_line(&details[i]), caption_size, caption_text, window)
                                > 1
                        }
                    }
            });
            let captions = Captions {
                names,
                details: &details,
                kinds,
                source,
                controls: &controls,
                kept_lines: &kept_lines,
                kept_wraps,
            };
            let names = in_frame::measured_height(
                captions.build(false, [false; 2], &p, cx),
                width,
                window,
                cx,
            );
            let dimensions = in_frame::measured_height(
                captions.build(true, [false; 2], &p, cx),
                width,
                window,
                cx,
            );
            let empty = [0, 1].map(|i| {
                (kinds[i] == Details::InItsPlace).then(|| {
                    InPlace::measured(&details[i], shorts[i], band_size, caption_text, window)
                })
            });
            let fit = Rc::new(CaptionFit {
                natural,
                kept_lines,
                kept_wraps,
                names,
                dimensions,
                empty,
            });
            *caption_fit.borrow_mut() = Some((inputs.key(), Rc::clone(&fit)));
            fit
        });
        let natural = measured.natural;
        let band = answers
            .iter()
            .any(Option::is_some)
            .then(|| (band_lines, natural.into_iter().max().unwrap_or(0)));
        let note_room = width - window.rem_size() * 1.5;
        let wraps = [
            (scale_notice.as_str(), &SCALE_LINE),
            (guidance, &GUIDANCE_LINE),
        ]
        .map(|(text, cache)| one_line_width(text, cache, note_size, window) > note_room);
        let (kept_lines, empty) = (&measured.kept_lines, &measured.empty);
        let captions = Captions {
            names,
            details: &details,
            kinds,
            source,
            controls: &controls,
            kept_lines,
            kept_wraps: measured.kept_wraps,
        };
        let fit = Beneath {
            room: bounds.size.height,
            names: measured.names,
            dimensions: measured.dimensions,
            footer: footer_room,
            notes: (note_line + note_pad) * 2.,
            band,
            stage: stage_min,
        }
        .fit();
        let note_lines = note_lines(
            fit.below - fit.band_height,
            wraps,
            2,
            note_line,
            note_pad,
            stage_min,
        );
        let area =
            fit.below - fit.band_height - notes_height(wraps, note_lines, note_line, note_pad);
        let empty_lines = ((area - window.rem_size()) / band_lines.line)
            .floor()
            .clamp(0., 64.) as usize;
        let said = [0, 1].map(|i| {
            fit.image_shown && empty_lines > 0 && drawn(i) && kinds[i] == Details::InItsPlace
        });
        #[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
        IN_PLACE.set([None, None]);
        let empties = said.contains(&true).then(|| {
            div()
                .debug_selector(|| "image-side-empties".into())
                .absolute()
                .inset_0()
                .flex()
                .children([0, 1].into_iter().filter(|i| drawn(*i)).map(|i| {
                    let empty = said[i].then(|| {
                        let text = details[i].clone();
                        let InPlace { short, lines, cut } = empty[i]
                            .as_ref()
                            .map(|room| room[empty_lines.min(2) - 1].clone())
                            .unwrap_or_default();
                        let drawn = shorts[i]
                            .filter(|_| short)
                            .map_or_else(|| text.clone(), str::to_owned);
                        #[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
                        IN_PLACE.with(|drawn| {
                            drawn.borrow_mut()[i] = Some(InPlaceDrawn {
                                lines: lines.clone(),
                                tooltip: cut.then(|| text.clone()),
                            })
                        });
                        let whole = text.clone();
                        native_accessibility::static_text(
                            div()
                                .id(("image-side-empty", i))
                                .debug_selector(move || format!("image-side-empty-{i}")),
                            text,
                        )
                        .min_w_0()
                        .text_center()
                        .text_size(band_size)
                        .text_color(rgb(p.muted))
                        .when(cut, |line| {
                            line.tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(whole.clone())
                                    .build(window, cx)
                            })
                        })
                        .child(
                            div()
                                .debug_selector(move || format!("image-side-empty-{i}: {drawn}"))
                                .children(lines.into_iter().enumerate().map(|(n, line)| {
                                    div()
                                        .debug_selector(move || {
                                            format!("image-side-empty-{i}-line-{n}")
                                        })
                                        .truncate()
                                        .child(line)
                                })),
                        )
                    });
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .px_3()
                        .py_2()
                        .children(empty)
                }))
        });
        let mut left = Vec::new();
        if note_lines == 0 {
            left.extend([scale_notice.clone(), guidance.to_owned()]);
        }
        let footer = match footer {
            Some(footer) if !fit.footer => {
                left.push(footer.line.to_string());
                None
            }
            footer => footer.map(|footer| footer.element),
        };
        let described = !left.is_empty();
        let description = SharedString::from(left.join(". "));
        let band_keeps = described && !fit.image_shown && band.is_some();
        let captions_keep = described && !fit.image_shown && band.is_none();
        let band = band.map(|_| {
            div()
                .debug_selector(|| "image-open-notes".into())
                .flex()
                .flex_shrink_0()
                .when(!fit.image_shown, |band| band.flex_1())
                .max_h(fit.below.max(px(0.)))
                .overflow_hidden()
                .children(
                    answers
                        .into_iter()
                        .enumerate()
                        .filter(|(index, _)| !source || *index == 1)
                        .map(|(i, answer)| {
                            div()
                                .flex_1()
                                .min_w_0()
                                .px_3()
                                .when_some(answer, |half, answer| {
                                    let clamp =
                                        (natural[i] > fit.band_lines).then_some(fit.band_lines);
                                    half.debug_selector(move || format!("image-side-note-{i}"))
                                        .bg(rgb(p.panel))
                                        .when(fit.image_shown, |half| {
                                            half.border_b_1().border_color(rgb(p.border))
                                        })
                                        .when(fit.band_padded, |half| half.py_1())
                                        .child(native_accessibility::recorded(
                                            answer.short_line(clamp, cx),
                                        ))
                                })
                        }),
                )
        });
        let band = band.map(|band| {
            if band_keeps {
                note_compact_label("image-open-notes", &description);
                note_compact_label("image-open-notes-name", &SharedString::from(details_label));
            }
            native_accessibility::recorded(
                div()
                    .id("image-open-notes")
                    .role(Role::Group)
                    .flex()
                    .flex_col()
                    .map(|wrapper| {
                        if fit.image_shown {
                            wrapper.flex_shrink_0()
                        } else {
                            wrapper.flex_1().min_h_0()
                        }
                    })
                    .when(band_keeps, |wrapper| {
                        wrapper
                            .aria_label(details_label)
                            .aria_description(description.clone())
                    })
                    .child(in_frame::probed(band, "image-open-notes")),
            )
        });
        let canvas = fit.image_shown.then(|| {
            let name = image_label.unwrap_or(details_label);
            if described {
                note_compact_label("image-canvas-area", &description);
                note_compact_label("image-canvas-area-name", &SharedString::from(name));
            }
            in_frame::probed(
                div()
                    .id("image-canvas-area")
                    .debug_selector(|| "image-canvas-area".into())
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(native_accessibility::recorded(
                        div()
                            .id("image-canvases")
                            .size_full()
                            .min_w_0()
                            .flex()
                            .when(described, |area| {
                                area.role(if image_label.is_some() {
                                    Role::Image
                                } else {
                                    Role::Group
                                })
                                .aria_label(name)
                                .aria_description(description.clone())
                            })
                            .children(canvases),
                    ))
                    .children(empties),
                "image-canvas-area",
            )
        });
        let captions = native_accessibility::recorded(
            captions
                .build(fit.dimensions, said, &p, cx)
                .id("image-captions")
                .role(Role::Group)
                .when(captions_keep, |row| {
                    row.aria_label(details_label)
                        .aria_description(description.clone())
                }),
        );
        div()
            .debug_selector(|| "image-captions-and-stage".into())
            .size_full()
            .flex()
            .flex_col()
            .child(captions)
            .child(in_frame::probed(
                div()
                    .debug_selector(|| "image-stage-room".into())
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .children(band)
                    .children(canvas)
                    .children(comparison_note(
                        "image-source-scale",
                        scale_notice,
                        note_lines,
                        SCALE_NOTE,
                        width,
                        window,
                        &p,
                    ))
                    .children(comparison_note(
                        "image-interaction-guidance",
                        guidance.into(),
                        note_lines,
                        GUIDANCE_NOTE,
                        width,
                        window,
                        &p,
                    )),
                "image-stage-room",
            ))
            .children(footer)
            .into_any_element()
    })
    .named("image-comparison");
    let holds = source && view.quick_source_image_holds;
    let root = div()
        .id(IMAGE_ROOT)
        .size_full()
        .flex()
        .flex_col()
        .when(holds, |root| {
            root.debug_selector(|| "quick-source-image".into())
                .role(Role::Group)
                .aria_label(view.quick_source_reason.0.clone())
                .track_focus(&view.source_focus.clone().tab_stop(true))
                .children(node_path_probe(|| QUICK_SOURCE_FOCUS_PATH.into()))
        });
    native_accessibility::recorded(
        root.when(!copies.is_empty(), |element| {
            element.child(
                div()
                    .debug_selector(|| "image-captured-actions".into())
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .children(copies),
            )
        })
        .children(gif_controls(&view, &host, cx))
        .child(in_frame::probed(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .bg(rgb(p.panel))
                .border_b_1()
                .border_color(rgb(p.border))
                .debug_selector(|| "image-toolbar".into())
                .map(|element| {
                    if source {
                        element.child(zoom_group)
                    } else if zooms_lead {
                        element
                            .child(div().w_full().flex().child(modes))
                            .child(zoom_group)
                    } else if !forms.zooms_labelled {
                        element.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(modes)
                                .child(zoom_group),
                        )
                    } else {
                        element.child(modes).child(zoom_group)
                    }
                })
                .children(open_group)
                .when(!source && state.mode != Mode::SideBySide, |element| {
                    element.child(adjust)
                }),
            "image-toolbar",
        ))
        .child(beneath),
    )
    .into_any_element()
}

fn image_canvas(
    view: &ImageCompareView<'_>,
    host: &Rc<dyn ImageCompareHost>,
    side: Option<usize>,
    cx: &App,
) -> AnyElement {
    let colors = palette(cx);
    let geometry = image_geometry_of(Some([view.old, view.new]));
    let extent = geometry.extent;
    let zoom = view.zoom;
    let (mode, amount, pan) = (view.state.mode, view.state.amount, view.state.pan);
    let both = view.images.iter().all(Option::is_some);
    let (key, duration, timeline) = gif_context(view.images, Some([view.old, view.new]));
    let position = view
        .state
        .playback
        .position(key, duration, std::time::Instant::now());
    let playing = !cx.reduce_motion() && timeline.is_some() && view.state.playback.playing(key);

    let drag_host = Rc::clone(host);
    let scroll_host = Rc::clone(host);
    let pinch_host = Rc::clone(host);
    let bounds_host = Rc::clone(host);
    let mut element = div()
        .id(("image-composite", side.unwrap_or(2)))
        .relative()
        .flex_1()
        .size_full()
        .min_w_0()
        .overflow_hidden()
        .cursor(CursorStyle::OpenHand)
        .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
            drag_host.start_pan_drag(event.position, cx);
        })
        .on_scroll(move |event: &ScrollEvent, _, cx| {
            let delta = event.delta.pixel_delta(px(24.));
            scroll_host.pan_by([f32::from(delta.x), f32::from(delta.y)], cx);
            cx.stop_propagation();
        })
        .on_pinch(move |event: &PinchEvent, _, cx| {
            if !event.delta.is_finite() || event.delta == 0. {
                return;
            }
            pinch_host.pinch_zoom(event.delta, extent, cx);
            cx.stop_propagation();
        })
        .child(checkerboard(colors))
        .child(
            canvas(
                move |bounds, _, cx| {
                    bounds_host.set_bounds(bounds, cx);
                },
                move |_, _, window, _| {
                    if playing && side != Some(0) && window.is_window_active() {
                        window.request_animation_frame();
                    }
                },
            )
            .absolute()
            .inset_0(),
        );

    for (index, image) in view.images.iter().enumerate() {
        if side.is_some_and(|side| side != index) {
            continue;
        }
        let Some(image) = image.clone() else {
            continue;
        };
        let frame_index = [view.old, view.new][index]
            .animation
            .as_ref()
            .map_or(0, |timeline| timeline.frame_at(position));
        let opacity = if side.is_none() && mode == Mode::Overlay && index == 1 && both {
            amount
        } else {
            1.
        };
        let logical_size = geometry.sizes[index];
        let layer = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                image_lifetime::track(&image, window, cx);
                let (scale, origin, _) = layout(
                    [f32::from(bounds.size.width), f32::from(bounds.size.height)],
                    extent,
                    zoom,
                    pan,
                );
                let image_bounds = Bounds::new(
                    bounds.origin + point(px(origin[0]), px(origin[1])),
                    size(px(logical_size[0] * scale), px(logical_size[1] * scale)),
                );
                let mut mask = bounds;
                if side.is_none() && mode == Mode::Wipe && both {
                    if index == 0 {
                        mask.size.width *= amount;
                    } else {
                        mask.origin.x += bounds.size.width * amount;
                        mask.size.width *= 1. - amount;
                    }
                }
                let _ = window.paint_image(
                    mask,
                    image_bounds,
                    Corners::default(),
                    image.clone(),
                    frame_index,
                    false,
                );
            },
        )
        .absolute()
        .inset_0();
        element = element.child(div().absolute().inset_0().opacity(opacity).child(layer));
    }

    if side.is_none() && mode == Mode::Wipe && both {
        let wipe_host = Rc::clone(host);
        element = element.child(
            div()
                .id("wipe-divider")
                .absolute()
                .left(relative(amount))
                .top_0()
                .bottom_0()
                .w(px(12.))
                .ml(px(-6.))
                .cursor(CursorStyle::ResizeLeftRight)
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    wipe_host.set_drag(Some(Drag::Wipe), cx);
                    cx.stop_propagation();
                })
                .child(
                    div()
                        .absolute()
                        .left(px(5.))
                        .w(px(2.))
                        .h_full()
                        .bg(rgb(colors.accent)),
                )
                .child(
                    div()
                        .absolute()
                        .top(relative(0.5))
                        .left(px(-8.))
                        .w(px(28.))
                        .h(appearance::ui_size(40.))
                        .rounded(px(8.))
                        .bg(rgb(colors.accent))
                        .text_color(rgb(colors.accent_foreground))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child("↔"),
                ),
        );
    }

    element.into_any_element()
}

fn pan_items(
    menu: gpui_kit::component::menu::PopupMenu,
    host: Rc<dyn ImageCompareHost>,
    room: [bool; 4],
) -> gpui_kit::component::menu::PopupMenu {
    PANS.iter()
        .zip(room)
        .fold(menu, |menu, (&(_, _, name, delta), room)| {
            let item_host = Rc::clone(&host);
            menu.item(
                PopupMenuItem::new(name)
                    .disabled(!room)
                    .on_click(move |_, _, cx| {
                        item_host.pan_by(delta, cx);
                    }),
            )
        })
}

#[cfg(test)]
pub(crate) mod note_tests {
    use super::*;
    use ::core::prelude::v1::test;
    use gitturtle_preview_ui::test_support::{frame, init_app, phrase_tests::drawn_lines};
    use gitturtle_ui::text_layout::{MEASURED, PREPARED, PreparedPhrases, WRAPPED};

    /// A note of phrases that wraps breaks between them where its lines hold it that way,
    /// and stays the clamped text where they do not; on one line it is one text.
    #[gpui::test]
    fn a_wrapped_note_of_phrases_breaks_between_them(cx: &mut gpui_kit::TestAppContext) {
        const NOTE: &str = "Drag the divider · Before on the left, After on the right · Tab to controls for keyboard adjustment";
        struct Note(Pixels);
        impl Render for Note {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let p = palette(cx);
                div().w(self.0).children(comparison_note(
                    "probe-note",
                    NOTE.to_owned(),
                    2,
                    GUIDANCE_NOTE,
                    self.0,
                    window,
                    &p,
                ))
            }
        }
        init_app(cx);
        let (note, cx) = cx.add_window_view(|_, _| Note(px(2000.)));
        let (extent, inset) = cx.update(|window, _| {
            let size = appearance::ui_text(10.);
            (
                one_line_width(NOTE, &GUIDANCE_LINE, size, window),
                window.rem_size() * 1.5,
            )
        });
        let draw_at = |width: Pixels, cx: &mut VisualTestContext| {
            note.update(cx, |note, cx| {
                note.0 = width;
                cx.notify();
            });
            frame(cx);
        };
        draw_at(extent + inset + px(8.), cx);
        assert!(cx.debug_bounds("probe-note").is_some());
        assert!(
            cx.debug_bounds("probe-note-0").is_none(),
            "one line is one text"
        );
        draw_at(extent * 0.66 + inset, cx);
        let lines = drawn_lines(cx, "probe-note", NOTE);
        let read: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(read.len(), 2, "{read:?}");
        assert_eq!(read.join(" "), NOTE);
        assert!(
            read.iter().all(|line| !line.starts_with(['·', '/'])),
            "{read:?}"
        );
        draw_at(extent * 0.25 + inset, cx);
        assert!(cx.debug_bounds("probe-note").is_some());
        assert!(
            cx.debug_bounds("probe-note-0").is_none(),
            "a note its lines cannot hold by phrase stays the clamped text"
        );
    }

    /// A note that wraps counts its lines once per text, size and room, by phrase or as one
    /// wrapping text, however many frames draw it: each frame of a playback draws the
    /// comparison, and the note built its phrases and measured their runs again in every one
    /// (code review of FU30-D6c).
    #[gpui::test]
    fn a_wrapped_note_counts_its_lines_once_per_text_size_and_room(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        const NOTE: &str = "Drag the divider · Before on the left, After on the right · Tab to controls for keyboard adjustment";
        const LONGER: &str = "Drag the divider · Before on the left, After on the right · Tab to the controls for keyboard adjustment";
        const SENTENCE: &str = "An absent or unavailable side stays empty. The available image is shown at full opacity.";
        struct Note {
            width: Pixels,
            text: &'static str,
            weight: FontWeight,
        }
        impl Render for Note {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let p = palette(cx);
                let style = TextStyleRefinement {
                    font_weight: Some(self.weight),
                    ..Default::default()
                };
                let note = window.with_text_style(Some(style), |window| {
                    comparison_note(
                        "probe-note",
                        self.text.to_owned(),
                        2,
                        GUIDANCE_NOTE,
                        self.width,
                        window,
                        &p,
                    )
                });
                div().w(self.width).children(note)
            }
        }
        // From nothing before the window opens, which draws its first frame, and for each
        // seed that follows another on this thread, whose counts these caches would answer.
        PREPARED.set(0);
        MEASURED.set(0);
        WRAPPED.set(0);
        GUIDANCE_PHRASE_LINES.take();
        GUIDANCE_WRAPPED_LINES.take();
        init_app(cx);
        let (note, cx) = cx.add_window_view(|_, _| Note {
            width: px(4000.),
            text: NOTE,
            weight: FontWeight::NORMAL,
        });
        let counts = || (PREPARED.get(), MEASURED.get(), WRAPPED.get());
        assert_eq!(counts(), (0, 0, 0), "a note on one line counts nothing");
        // A width for the share of the note's one line, at the size the window is at.
        let share = |of: f32, cx: &mut VisualTestContext| {
            cx.update(|window, _| {
                one_line_width(NOTE, &GUIDANCE_LINE, appearance::ui_text(10.), window) * of
                    + window.rem_size() * 1.5
            })
        };
        let draw = |change: &dyn Fn(&mut Note), frames: usize, cx: &mut VisualTestContext| {
            note.update(cx, |note, cx| {
                change(note);
                cx.notify();
            });
            frame(cx);
            for _ in 0..frames {
                note.update(cx, |_, cx| cx.notify());
                frame(cx);
            }
        };
        let by_phrase = |cx: &mut VisualTestContext| cx.debug_bounds("probe-note-0").is_some();

        let width = share(0.95, cx);
        draw(&|note| note.width = width, 8, cx);
        assert!(by_phrase(cx), "the note is laid out by phrase");
        assert_eq!(
            counts(),
            (2, 2, 0),
            "counted once and laid out once, however many frames draw it"
        );

        draw(&|note| note.width = width - px(1.), 8, cx);
        assert!(by_phrase(cx));
        assert_eq!(counts(), (3, 3, 0), "a new room counts it once more");

        draw(&|note| note.weight = FontWeight::BOLD, 8, cx);
        assert!(by_phrase(cx));
        assert_eq!(counts(), (4, 4, 0), "a new font counts it once more");
        draw(&|note| note.weight = FontWeight::NORMAL, 0, cx);
        assert_eq!(counts(), (5, 5, 0));

        // At the width it has, so the new size is the only change a frame draws.
        cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
        draw(&|_| {}, 8, cx);
        assert!(by_phrase(cx));
        assert_eq!(
            counts(),
            (6, 7, 0),
            "a new size counts it once more, and the line measures its runs at it"
        );

        draw(&|note| note.text = LONGER, 8, cx);
        assert!(by_phrase(cx));
        assert_eq!(
            counts(),
            (8, 9, 0),
            "a new text is counted once and laid out once"
        );

        let narrow = share(0.25, cx);
        draw(&|note| note.width = narrow, 8, cx);
        assert!(!by_phrase(cx), "its lines cannot hold it by phrase");
        assert_eq!(
            counts(),
            (9, 10, 1),
            "where the phrases do not fit, it is counted as one text, once"
        );

        draw(&|note| note.text = SENTENCE, 8, cx);
        assert_eq!(
            counts(),
            (9, 10, 2),
            "a note with no phrases is counted only as one text, once"
        );
        // A size of its own in the key: a note's moves only with the interface's, which the
        // rest of the key also holds, so no note draws this.
        cx.update(|window, _| {
            let count = |size, lines| {
                counted_lines(
                    &GUIDANCE_WRAPPED_LINES,
                    SENTENCE,
                    size,
                    px(100.),
                    window,
                    || lines,
                )
            };
            assert_eq!(count(px(10.), 1), 1);
            assert_eq!(
                count(px(10.), 2),
                1,
                "the same size answers what it counted"
            );
            assert_eq!(count(px(11.), 2), 2, "another size counts again");
        });
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }

    /// A note drawn by phrase takes no more than its lines, at each device pixel of width
    /// around the narrowest that holds them, at the text sizes and display scales where its
    /// padding is not a whole number of device pixels: layout rounds that padding, so its
    /// line's box stood up to a device pixel narrower than the room it was counted in, and a
    /// note counted as fitting two lines drew three, past the height the image left it
    /// (code review of FU30-D6c).
    #[gpui::test]
    fn a_note_drawn_by_phrase_takes_no_more_than_its_lines(cx: &mut gpui_kit::TestAppContext) {
        const NOTES: [&str; 3] = [
            "Drag the divider · Before on the left, After on the right · Tab to controls for keyboard adjustment",
            "Linked zoom and pan · Drag or scroll to move · Equal source coordinates stay aligned",
            "Animated GIF · 100% = 42.0% of source size · Both versions share the same scale",
        ];
        struct Note(Pixels, &'static str);
        impl Render for Note {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let p = palette(cx);
                div().w(self.0).children(comparison_note(
                    "probe-note",
                    self.1.to_owned(),
                    2,
                    GUIDANCE_NOTE,
                    self.0,
                    window,
                    &p,
                ))
            }
        }
        init_app(cx);
        let (note, cx) = cx.add_window_view(|_, _| Note(px(2000.), NOTES[0]));
        let mut failures = Vec::new();
        let mut by_phrase = 0;
        for text in NOTES {
            for size in [13, 14, 17, 18, 20] {
                cx.update(|window, cx| appearance::apply_text_sizes(size, 12, window, cx));
                for scale in [1., 1.25, 1.5, 2.] {
                    cx.update(|window, _| window.set_scale_factor(scale));
                    let (holds, inset) = cx.update(|window, _| {
                        let mut style = window.text_style();
                        style.font_size = appearance::ui_text(10.).into();
                        let text = SharedString::from(text);
                        let prepared = PreparedPhrases::prepare(None, &text, &style, window);
                        let (mut under, mut holds) = (1f32, 4000f32);
                        while holds - under > 1. / 64. {
                            let middle = (under + holds) / 2.;
                            if prepared.flow(Some(px(middle)), |_, _| {}).lines <= 2 {
                                holds = middle;
                            } else {
                                under = middle;
                            }
                        }
                        (holds, f32::from(window.rem_size()) * 1.5)
                    });
                    let widths = ((holds + inset - 3.) * scale).floor() as i32
                        ..=((holds + inset + 3.) * scale).ceil() as i32;
                    for device in widths {
                        note.update(cx, |note, cx| {
                            note.0 = px(device as f32 / scale);
                            note.1 = text;
                            cx.notify();
                        });
                        frame(cx);
                        if cx.debug_bounds("probe-note-0").is_none() {
                            continue;
                        }
                        by_phrase += 1;
                        let lines = drawn_lines(cx, "probe-note", text).len();
                        if lines > 2 {
                            failures.push(format!(
                                "{size} pt, {scale}x, {device} device px, {text:?}: {lines} lines"
                            ));
                        }
                    }
                }
            }
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
        assert!(
            by_phrase >= 100,
            "the sweep drew only {by_phrase} by phrase"
        );
        assert!(
            failures.is_empty(),
            "{} of {by_phrase} notes took more than their lines:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }
}
