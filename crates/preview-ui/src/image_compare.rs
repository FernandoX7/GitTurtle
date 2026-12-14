#![forbid(unsafe_code)]

//! GPU composition over bounded worker-decoded images. No pixels are copied on drag.
use crate::gif_playback;
use gitturtle_ui::a11y::{self as native_accessibility};
pub use gitturtle_ui::text_layout::{on_device_pixel, on_device_pixel_at, wrapped_lines};
use gitturtle_ui::{self, copy_feedback};
use gpui_kit::component::button::Button;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{self, prelude::*, *};

/// The image comparison's root element ID, which Quick source's reading
/// placeholder takes while a re-read holds the focus the image held
/// (`GitTurtle::quick_source_pane`), so one node holds it throughout.
pub const IMAGE_ROOT: &str = "image-comparison-root";

/// The comparison modes, in their group's order.
pub const MODES: [(Mode, &str); 3] = [
    (Mode::SideBySide, "Side by side"),
    (Mode::Overlay, "Overlay"),
    (Mode::Wipe, "Wipe"),
];
/// The zoom choices, in their group's order; 0 fits the image.
pub const ZOOMS: [(f32, &str); 4] = [(0., "Fit"), (0.5, "50%"), (1., "100%"), (2., "200%")];
/// Width probe labels for the zoom menu trigger, including the widest pinch
/// zoom label (`400%` / `888%`) so pinch-zooming never shifts sibling controls.
pub const ZOOM_MENU_WIDTH_LABELS: [&str; 5] = ["Fit", "50%", "100%", "200%", "888%"];
/// The pan's directions, in their group's order: each arrow's ID, its glyph,
/// its name, which the Pan menu's item reads, and how far it moves the
/// images.
pub const PANS: [(&str, &str, &str, [f32; 2]); 4] = [
    ("pan-left", "←", "Pan left", [80., 0.]),
    ("pan-right", "→", "Pan right", [-80., 0.]),
    ("pan-up", "↑", "Pan up", [0., 80.]),
    ("pan-down", "↓", "Pan down", [0., -80.]),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    SideBySide,
    Overlay,
    Wipe,
}
#[derive(Clone, Copy)]
pub enum Drag {
    Pan(Point<Pixels>, [f32; 2]),
    Wipe,
}
pub struct State {
    pub mode: Mode,
    pub amount: f32,
    pub pan: [f32; 2],
    pub bounds: Bounds<Pixels>,
    pub drag: Option<Drag>,
    pub playback: gif_playback::Playback,
    /// The focus handle each side's open control tracks, wherever the
    /// comparison places it ([`crate::system_preview::Target::tracking`]).
    pub open_focus: std::cell::OnceCell<[FocusHandle; 2]>,
    /// What the room beneath the toolbar last measured, with what it was
    /// measured for ([`CaptionFit`]), made with the state's first comparison.
    /// A copy starts without it, allocating nothing.
    pub caption_fit: std::cell::OnceCell<CaptionCache>,
}
impl Clone for State {
    fn clone(&self) -> Self {
        Self {
            mode: self.mode,
            amount: self.amount,
            pan: self.pan,
            bounds: self.bounds,
            drag: None,
            playback: self.playback.clone(),
            open_focus: self.open_focus.clone(),
            caption_fit: std::cell::OnceCell::new(),
        }
    }
}

#[derive(Debug)]
pub struct Geometry {
    pub sizes: [[f32; 2]; 2],
    pub extent: [f32; 2],
    pub source_scale: f32,
}
pub fn source_geometry(sides: [Option<[u32; 4]>; 2]) -> Geometry {
    // Compare in one common source coordinate system. Different thumbnail reductions
    // must never conceal an image resize or make equal-size originals look different.
    let source_scale = sides.iter().flatten().fold(1.0_f32, |scale, side| {
        scale
            .min(side[2] as f32 / side[0].max(1) as f32)
            .min(side[3] as f32 / side[1].max(1) as f32)
    });
    let sizes = sides.map(|side| {
        side.map_or([0., 0.], |s| {
            [s[0] as f32 * source_scale, s[1] as f32 * source_scale]
        })
    });
    let extent = [
        sizes[0][0].max(sizes[1][0]).max(1.),
        sizes[0][1].max(sizes[1][1]).max(1.),
    ];
    Geometry {
        sizes,
        extent,
        source_scale,
    }
}
impl State {
    /// The focus handles the sides' open controls track, once drawn.
    #[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
    pub fn open_focus(&self) -> Option<[FocusHandle; 2]> {
        self.open_focus.get().cloned()
    }
}
impl Default for State {
    fn default() -> Self {
        Self {
            mode: Mode::SideBySide,
            amount: 0.5,
            pan: [0.; 2],
            bounds: Bounds::default(),
            drag: None,
            playback: gif_playback::Playback::default(),
            open_focus: std::cell::OnceCell::new(),
            caption_fit: std::cell::OnceCell::new(),
        }
    }
}

pub fn layout(
    viewport: [f32; 2],
    extent: [f32; 2],
    zoom: f32,
    pan: [f32; 2],
) -> (f32, [f32; 2], [f32; 2]) {
    let scale = if zoom == 0. {
        ((viewport[0] - 32.).max(1.) / extent[0].max(1.))
            .min((viewport[1] - 32.).max(1.) / extent[1].max(1.))
            .min(1.)
    } else {
        zoom
    };
    let maximum = [
        (extent[0] * scale - viewport[0]).max(0.),
        (extent[1] * scale - viewport[1]).max(0.),
    ];
    let offset = [pan[0].clamp(-maximum[0], 0.), pan[1].clamp(-maximum[1], 0.)];
    let origin = [
        ((viewport[0] - extent[0] * scale) / 2.).max(0.) + offset[0],
        ((viewport[1] - extent[1] * scale) / 2.).max(0.) + offset[1],
    ];
    (scale, origin, maximum)
}

/// Quick source's image named by its format and its source's size, "PNG
/// image · 640 × 480", or, decoded into nothing, by the first line of why.
pub fn source_image_name(side: &crate::types::ImageSide) -> SharedString {
    match &side.image {
        Some(image) => format!(
            "{} image · {} × {}",
            image.format.split(" · ").next().unwrap_or_default(),
            image.original_width,
            image.original_height
        )
        .into(),
        None => side
            .message
            .as_deref()
            .and_then(gitturtle_ui::text_layout::first_line)
            .map_or(
                SharedString::new_static("Image · no preview"),
                native_accessibility::bounded_accessible_text,
            ),
    }
}

/// What side `index` says where its file is absent: that it has no image,
/// and on a second line why, which holds in any comparison, not only a
/// commit's: Before has no file where it was added, After none where it was
/// deleted. "No image on this side" alone left the cause unsaid, and once
/// the footer's "Added" gave way nothing on screen said the file was added.
pub fn absent_side(index: usize) -> &'static str {
    if index == 0 {
        "No image on this side\nThe file was added"
    } else {
        "No image on this side\nThe file was deleted"
    }
}

/// The one short line side `index` draws where its file is absent and its
/// two lines ([`absent_side`]) cannot both be drawn whole, each sentence on
/// one line: the cause is the
/// point of the second line, so it is said in the fewest words, and only
/// this line ends in an ellipsis where even it does not fit (two lines once
/// lost the cause at 461 × 490, "No image on / this side / The file…").
/// Its label and its reason meet at its colon, where it breaks wherever it
/// takes two lines ([`short_lines`]). `None` for a side with an image or
/// one that says why it could not be shown.
pub fn absent_short(index: usize, side: &crate::types::ImageSide) -> Option<&'static str> {
    (side.image.is_none() && side.message.is_none()).then_some(if index == 0 {
        "No image: file added"
    } else {
        "No image: file deleted"
    })
}

/// `details` on one line, as an absent side keeps it beneath its name in
/// Overlay and Wipe where that line holds it, and as a side that says why
/// its image could not be shown keeps it there once the dimensions give
/// way: its lines joined.
pub fn one_line(details: &str) -> String {
    details.replace('\n', " · ")
}

/// What side `index`'s caption says below its name: its dimensions and
/// format, with the preview's own where it was scaled and any notice, or why
/// it shows no image ([`absent_side`] where its file is absent).
pub fn side_details(index: usize, side: &crate::types::ImageSide) -> String {
    let details = side
        .image
        .as_ref()
        .map(|image| {
            format!(
                "{} × {} · {}{}",
                image.original_width,
                image.original_height,
                image.format,
                if image.width != image.original_width || image.height != image.original_height {
                    format!(" · preview {} × {}", image.width, image.height)
                } else {
                    String::new()
                }
            )
        })
        .unwrap_or_else(|| {
            side.message
                .clone()
                .unwrap_or_else(|| absent_side(index).into())
        });
    if side.image.is_some() {
        side.message
            .as_ref()
            .map_or(details.clone(), |notice| format!("{details} · {notice}"))
    } else {
        details
    }
}

/// `N` labels' widths laid out in whole pixels, under the line key they
/// were laid out for ([`group_width`]).
pub type LabelWidths<const N: usize> =
    std::cell::RefCell<Option<(gitturtle_ui::LineKey, [Pixels; N])>>;

/// The lines a text takes, under the font and sizes, the text, its size and its room they
/// were counted for ([`counted_lines`]).
pub type LineCount =
    std::cell::RefCell<Option<(gitturtle_ui::LineKey, String, Pixels, Pixels, usize)>>;

thread_local! {
    /// Each side caption's name, laid out.
    pub static BEFORE_CAPTION: gitturtle_ui::TextWidth = const { std::cell::RefCell::new(None) };
    pub static AFTER_CAPTION: gitturtle_ui::TextWidth = const { std::cell::RefCell::new(None) };
    /// The labelled mode and zoom groups' labels, each laid out
    /// ([`group_width`]).
    pub static MODE_GROUP: LabelWidths<3> = const { std::cell::RefCell::new(None) };
    pub static ZOOM_GROUP: LabelWidths<4> = const { std::cell::RefCell::new(None) };
    /// The pan's four arrows, each laid out.
    pub static PAN_ARROWS: LabelWidths<4> = const { std::cell::RefCell::new(None) };
    /// Each menu's label, laid out: the modes', the widest zoom's and the Pan
    /// menu's.
    pub static MODE_MENU: gitturtle_ui::TextWidth = const { std::cell::RefCell::new(None) };
    pub static WIDEST_ZOOM: gitturtle_ui::TextWidth = const { std::cell::RefCell::new(None) };
    pub static PAN_MENU: gitturtle_ui::TextWidth = const { std::cell::RefCell::new(None) };
    /// The overlay's or the wipe's adjustment: its line and its controls.
    pub static ADJUST_LINE: gitturtle_ui::TextWidth = const { std::cell::RefCell::new(None) };
    pub static ADJUST_VALUE: gitturtle_ui::TextWidth = const { std::cell::RefCell::new(None) };
    pub static ADJUST_GROUP: LabelWidths<3> = const { std::cell::RefCell::new(None) };
    /// The scale notice and the guidance, each laid out as one line.
    pub static SCALE_LINE: gitturtle_ui::TextWidth = const { std::cell::RefCell::new(None) };
    pub static GUIDANCE_LINE: gitturtle_ui::TextWidth = const { std::cell::RefCell::new(None) };
    /// The lines each takes by phrase and as one wrapping text.
    pub static SCALE_PHRASE_LINES: LineCount = const { std::cell::RefCell::new(None) };
    pub static SCALE_WRAPPED_LINES: LineCount = const { std::cell::RefCell::new(None) };
    pub static GUIDANCE_PHRASE_LINES: LineCount = const { std::cell::RefCell::new(None) };
    pub static GUIDANCE_WRAPPED_LINES: LineCount = const { std::cell::RefCell::new(None) };
}

/// What a comparison note keeps between the frames that draw it ([`comparison_note`]).
#[derive(Clone, Copy)]
pub struct NoteCaches {
    pub line: &'static std::thread::LocalKey<gitturtle_ui::TextWidth>,
    pub phrase_lines: &'static std::thread::LocalKey<LineCount>,
    pub wrapped_lines: &'static std::thread::LocalKey<LineCount>,
}

pub const SCALE_NOTE: NoteCaches = NoteCaches {
    line: &SCALE_LINE,
    phrase_lines: &SCALE_PHRASE_LINES,
    wrapped_lines: &SCALE_WRAPPED_LINES,
};
pub const GUIDANCE_NOTE: NoteCaches = NoteCaches {
    line: &GUIDANCE_LINE,
    phrase_lines: &GUIDANCE_PHRASE_LINES,
    wrapped_lines: &GUIDANCE_WRAPPED_LINES,
};

/// Where a comparison's open controls stand ([`open_place`]): the room they
/// take their one form from, and whether that is on the sides' names' line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpenPlace {
    /// The narrower room a drawn caption's name leaves its control.
    pub room: Pixels,
    /// Whether both stand on the names' line, after each side's name.
    pub inline: bool,
}

/// Where both sides' open controls stand, in one form and one place, or
/// `None` where no side `offered` one, from the `rooms` each drawn caption's
/// name leaves its control: the narrower, every drawn caption counted
/// whether or not its side offers one, so an added or deleted image's one
/// control takes the place and form a changed image's two do. They stand on
/// the names' line, labelled where the label fits beside the name and
/// otherwise as the icon, wherever the icon ([`open_icon`]) fits there;
/// elsewhere the comparison places both together, Compare in its toolbar's
/// row and Stashes on a line beneath the names. Compare's images and
/// Stashes' take it alike. Chosen from the offering sides' captions alone,
/// an added image's one control kept a form and a place a changed image's
/// two had left, beside its shorter name.
pub fn open_place(
    offered: bool,
    rooms: impl IntoIterator<Item = Pixels>,
    window: &Window,
) -> Option<OpenPlace> {
    offered.then(|| {
        let room = rooms.into_iter().fold(px(f32::MAX), Pixels::min);
        OpenPlace {
            room,
            inline: room >= open_icon(window),
        }
    })
}

/// The open control's scaled 28 px icon as layout draws it, snapped to the
/// device's pixels.
pub fn open_icon(window: &Window) -> Pixels {
    window.pixel_snap(gitturtle_ui::appearance::ui_size(28.))
}

/// The room side `index`'s caption leaves its open control on its first line
/// in a caption `caption` wide: the caption less its `px_3` either side and
/// `gap_2`, and its 11 pt medium `name`.
pub fn caption_room(index: usize, caption: Pixels, name: &str, window: &Window) -> Pixels {
    let cache = if index == 0 {
        &BEFORE_CAPTION
    } else {
        &AFTER_CAPTION
    };
    let text = gitturtle_ui::cached_text_width(cache, name, window, || {
        let size = gitturtle_ui::appearance::ui_text(11.);
        gitturtle_ui::shaped_width(name, size, FontWeight::MEDIUM, window).ceil()
    });
    caption - window.rem_size() * (0.75 * 2. + 0.5) - text
}

/// The labelled group of `names` as the toolbar draws it on this display's
/// device pixels: each the shared `button` helper's 10 px of padding either
/// side on a whole device pixel, halves toward zero (`Window::pixel_snap`),
/// around its 12 pt label rounded up to a whole pixel and then to a device
/// pixel (`gitturtle_ui::laid_out_text_width`), at least its 28 px square on
/// one, and `gap_1` apart, each gap on one. The labels are laid out again
/// only when the font or the sizes change, and cached in whole pixels, which
/// the display's scale does not change, since the cache's key does not hold
/// it. Summed unrounded, the labelled modes were chosen for a room they were
/// drawn past: at 13 pt and scale 1.2 they ran 1.17 px into the toolbar's
/// padding in a 577 px window.
pub fn group_width<const N: usize>(
    names: &[&str; N],
    cache: &'static std::thread::LocalKey<LabelWidths<N>>,
    window: &Window,
) -> Pixels {
    let snap = |length: Pixels| window.pixel_snap(length);
    let labels = gitturtle_ui::cached_width(cache, &gitturtle_ui::LineKey::current(window), || {
        names.map(|name| {
            gitturtle_ui::line_widths(&[(name, gitturtle_ui::appearance::ui_text(12.))], window)
        })
    });
    on_device_pixel(
        labels
            .into_iter()
            .map(|label| {
                (gitturtle_ui::laid_out_text_width(label, window)
                    + snap(gitturtle_ui::appearance::ui_size(10.)) * 2.)
                    .max(snap(gitturtle_ui::appearance::ui_size(28.)))
            })
            .sum::<Pixels>()
            + snap(window.rem_size() * 0.25) * N.saturating_sub(1) as f32,
        window,
    )
}

/// One of the toolbar's menus reading `label` with its caret, as drawn on
/// this display's device pixels ([`widest_menu`]).
pub fn menu_width(
    label: &'static str,
    cache: &'static std::thread::LocalKey<gitturtle_ui::TextWidth>,
    window: &Window,
) -> Pixels {
    widest_menu(&[label], cache, window)
}

/// The room a toolbar `width` wide leaves its groups inside its 0.75 rem
/// padding as layout draws it, the padding on a whole device pixel, halves
/// toward zero (`Window::pixel_snap`), on its whole device pixel: `width` is
/// the column's, from its laid-out bounds, so on device pixels already, and
/// the room comes back on one, so a run as wide as the room is not taken
/// past it by float error. Measured unrounded, the room was half a pixel
/// wider than the drawn one at 13 pt and scale 1.2, where the 9.75 px
/// padding is drawn 10 px, and half a pixel narrower at scale 2, where it
/// is drawn 9.5 px.
pub fn drawn_room(width: Pixels, window: &Window) -> Pixels {
    on_device_pixel(
        width - window.pixel_snap(window.rem_size() * 0.75) * 2.,
        window,
    )
}

/// A menu reading the widest of `names`, which is its width whatever it
/// reads, so choosing one never changes the toolbar's rows or forms: as
/// layout draws the menu reading it on this display's device pixels, the
/// icon's inset either side, the shared `button` helper's 6 px gap and the
/// caret each on a whole device pixel, halves toward zero
/// (`Window::pixel_snap`), and the label rounded up to a whole pixel and
/// then to a device pixel (`gitturtle_ui::laid_out_text_width`). Summed
/// unrounded, it fell short of the menu drawn reading its widest choice: at
/// 18 pt and scale 2 the mode menu took 160.5 px and drew "Side by side"
/// 161 px wide, half a pixel wider than "Wipe", and ran half a pixel into
/// the toolbar's padding where the toolbar measured its row to fit.
pub fn widest_menu(
    names: &[&str],
    cache: &'static std::thread::LocalKey<gitturtle_ui::TextWidth>,
    window: &Window,
) -> Pixels {
    let snap = |length: Pixels| window.pixel_snap(length);
    // Cached in whole pixels, which the display's scale does not change.
    let label = gitturtle_ui::cached_text_width(cache, &names.join("\n"), window, || {
        names
            .iter()
            .map(|name| {
                gitturtle_ui::line_widths(&[(name, gitturtle_ui::appearance::ui_text(12.))], window)
            })
            .fold(px(0.), Pixels::max)
    });
    on_device_pixel(
        snap(gitturtle_ui::appearance::ui_size(gitturtle_ui::ICON_INSET)) * 2.
            + snap(gitturtle_ui::appearance::ui_size(6.))
            + gitturtle_ui::laid_out_text_width(label, window)
            + snap(window.rem_size() * 0.875),
        window,
    )
}

/// The modes, the gap and the zoom menu `zoom` wide ([`widest_menu`]), one
/// run where the zoom menu shares the modes' row, as layout draws it on this
/// display's device pixels: the `gap` between the groups and the mode
/// menu's inset given back each on a whole device pixel, halves toward zero
/// (`Window::pixel_snap`), and the modes as drawn, their menu
/// ([`widest_menu`]) or labelled ([`group_width`]), on its whole device
/// pixel, to be held against the room as drawn ([`drawn_room`]). Summed
/// unrounded, the run fit the room where it was drawn wider: at 13 pt and
/// scale 1.2 the 9.75 px padding is drawn 10 px, the 6.5 px gap 6.67 px and
/// the 6 px inset 5.83 px, so a 175.25 px run measured for a 175.5 px room
/// took 211 device pixels of 210 and the zoom menu ended 0.83 px into the
/// toolbar's padding.
pub fn drawn_run(modes_labelled: bool, gap: Pixels, zoom: Pixels, window: &Window) -> Pixels {
    let modes = if modes_labelled {
        group_width(&MODES.map(|(_, name)| name), &MODE_GROUP, window)
    } else {
        widest_menu(&MODES.map(|(_, name)| name), &MODE_MENU, window)
            + window.pixel_snap(-gitturtle_ui::appearance::ui_size(gitturtle_ui::ICON_INSET))
    };
    on_device_pixel(modes + window.pixel_snap(gap) + zoom, window)
}

/// The overlay's or the wipe's 11 pt line at its widest, whatever the mode
/// and the amount: labelled ("After opacity · 100%"), and its value alone.
pub fn adjust_line(window: &Window) -> [Pixels; 2] {
    let size = gitturtle_ui::appearance::ui_text(11.);
    [
        gitturtle_ui::cached_text_width(&ADJUST_LINE, "labelled", window, || {
            ["After opacity · 100%", "Before width · 100%"]
                .iter()
                .map(|line| gitturtle_ui::line_widths(&[(line, size)], window))
                .fold(px(0.), Pixels::max)
        }),
        gitturtle_ui::cached_text_width(&ADJUST_VALUE, "100%", window, || {
            gitturtle_ui::line_widths(&[("100%", size)], window)
        }),
    ]
}

/// The overlay's or the wipe's adjustment as the toolbar draws it labelled,
/// at its widest `line`: the line, then − and + and 50:50, `gap_1` apart,
/// as layout draws them on this display's device pixels, the line rounded
/// up to one (`gitturtle_ui::laid_out_text_width`) and the gap on one.
pub fn adjust_width(line: [Pixels; 2], window: &Window) -> Pixels {
    on_device_pixel(
        gitturtle_ui::laid_out_text_width(line[0], window)
            + window.pixel_snap(window.rem_size() * 0.25)
            + group_width(&["−", "+", "50:50"], &ADJUST_GROUP, window),
        window,
    )
}

/// Which ways the images can still move from `pan`, at most `most` from
/// their start each way, in [`PANS`]' order: left and up move them back
/// towards their start, right and down further from it.
pub fn pan_room(pan: [f32; 2], most: [f32; 2]) -> [bool; 4] {
    [
        pan[0] < -0.01,
        pan[0] > -most[0] + 0.01,
        pan[1] < -0.01,
        pan[1] > -most[1] + 0.01,
    ]
}

/// What the image toolbar's groups take on one row in the frame being drawn,
/// from which [`ToolbarWidths::forms`] chooses the zooms' form and the pan's.
#[derive(Clone, Copy, Debug)]
pub struct ToolbarWidths {
    /// The toolbar's width inside its padding.
    pub room: Pixels,
    /// The `gap_2` between its groups, and between the zooms and the pan.
    pub gap: Pixels,
    /// The modes labelled, where they are drawn, whatever form they take.
    pub modes: Option<Pixels>,
    /// The zooms labelled, and as their menu, which is as wide as its widest
    /// choice whatever the zoom.
    pub zooms: [Pixels; 2],
    /// The pan's four arrows, and the one Pan menu they fold into, where the
    /// images pan (not a source image).
    pub pan: Option<[Pixels; 2]>,
    /// The sides' open controls, where they stand in the toolbar's row.
    pub opens: Option<Pixels>,
    /// The overlay's or the wipe's adjustment labelled at its widest, where
    /// drawn, whatever form it takes.
    pub adjust: Option<Pixels>,
    /// The display's scale factor, on whose device pixels every width above
    /// lies as layout draws it.
    pub scale: f32,
}

/// The form the pan's controls take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pan {
    /// Four arrows after the zooms.
    Arrows,
    /// One Pan menu after the zooms, offering the four directions.
    Menu,
    /// The four directions in the zoom menu, after the zooms.
    InZoomMenu,
}

/// What [`ToolbarWidths::forms`] chose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolbarForms {
    pub zooms_labelled: bool,
    /// The pan's form, where the images are zoomed past Fit.
    pub pan: Option<Pan>,
}

impl ToolbarForms {
    /// Whether the zoom menu leads a row, where the modes, the gap and the
    /// zoom menu at its widest take `row` of a toolbar `room` wide inside
    /// its padding, past that room, or where it is a `source` image's first
    /// group. The menus are as wide as their widest choices, and `row` and
    /// `room` are measured on the display's device pixels, the run by
    /// [`drawn_run`] and the room by [`drawn_room`], so `row` is the row as
    /// drawn; where the zoom menu does not lead, it and the modes
    /// are one run the layout never breaks, and where it leads the modes
    /// take their row whole, so the rows are the ones chosen here even where
    /// the layout rounds the column's width otherwise, and the zoom menu
    /// never gives its inset back on a row it shares. Leading within a
    /// pixel of fitting, it took a row of its own at 13 pt in a 461 × 490
    /// window, where in the bundled interface font the 157.25 px row fits
    /// the toolbar's 157.5 px, and the captions and the image moved down
    /// 34.5 px. Beside the Pan menu, which [`ToolbarWidths::forms`] chose
    /// only where the whole row fits, it never leads, so choosing a zoom
    /// never changes the rows: with a margin there, choosing 100% at 13 pt
    /// in a toolbar 355.5 to 356.5 px wide drew the Pan menu and took the
    /// modes a row of their own where Fit drew one.
    pub fn zooms_lead(self, source: bool, row: Pixels, room: Pixels) -> bool {
        !self.zooms_labelled && self.pan != Some(Pan::Menu) && (source || row > room)
    }
}

impl ToolbarWidths {
    /// Whether the toolbar's groups, with its zoom group `zooms` wide, fit
    /// one row: the modes and the adjustment counted labelled, the widest
    /// they are, so each form below changes at one width.
    pub fn fits(&self, zooms: Pixels) -> bool {
        let groups = [self.modes, Some(zooms), self.opens, self.adjust];
        let width = groups
            .iter()
            .flatten()
            .fold(px(0.), |row, &group| row + group);
        let gaps = groups.iter().flatten().count().saturating_sub(1) as f32;
        // On its whole device pixel, as the room is: summed in f32, groups
        // that fill the room exactly came a few ULP past it at scale 1.2.
        on_device_pixel_at(width + self.gap * gaps, self.scale) <= self.room
    }

    /// The zooms' form, and the pan's where the images are `panning`
    /// (zoomed past Fit). The pan follows the zooms in their group and takes
    /// a place beside them only where every group fits one row with it, so
    /// it never adds a row: four arrows beside labelled zooms, otherwise one
    /// Pan menu, and where not even that fits, the zoom menu's own items. The
    /// zooms keep their labels only where the Pan menu fits beside them so,
    /// at Fit too, so choosing a zoom never changes their form. Each form
    /// changes at one width, so a wider toolbar is never less labelled.
    ///
    /// A known choice follows: the modes, and overlaid or wiped the
    /// adjustment, are counted labelled whatever form they take, the modes
    /// even where they are drawn as their narrower menu. So below the
    /// labelled modes, the zoom menu and the Pan menu with their gaps, about
    /// 356 px of toolbar side by side at 13 pt (616.5 px overlaid or wiped,
    /// with the labelled adjustment), the pan always takes the zoom menu's
    /// items, even where the mode menu would leave the Pan menu room beside
    /// the zooms; counting the forms drawn instead would change the pan's
    /// form with the width the mode menu reads or the amount.
    ///
    /// Another: the adjustment is counted only overlaid or wiped, where it
    /// is drawn, so switching between Side by side and Overlay or Wipe can
    /// change the zooms' form, and the pan's with them, at a width where the
    /// labelled zooms fit one row beside the modes and the Pan menu but not
    /// beside the adjustment too: from 488 px of toolbar up to 724.5 px in
    /// `the_pan_folds_before_it_takes_a_row`'s widths, the zooms are
    /// labelled side by side and a menu overlaid or wiped. Counting the
    /// adjustment side by side as well would keep their form across the
    /// switch, but side by side every toolbar in that range, which wide
    /// windows give, would lose the labelled zooms it holds.
    pub fn forms(&self, panning: bool) -> ToolbarForms {
        let [labelled, menu] = self.zooms;
        let zooms_labelled = match self.pan {
            Some([_, pan]) => self.fits(labelled + self.gap + pan),
            None => labelled <= self.room,
        };
        let pan = self.pan.filter(|_| panning).map(|[arrows, pan]| {
            if zooms_labelled && self.fits(labelled + self.gap + arrows) {
                Pan::Arrows
            } else if zooms_labelled || self.fits(menu + self.gap + pan) {
                Pan::Menu
            } else {
                Pan::InZoomMenu
            }
        });
        ToolbarForms {
            zooms_labelled,
            pan,
        }
    }
}

#[cfg(any(any(test, feature = "test-support"), feature = "test-support"))]
thread_local! {
    /// Which ways the zoomed images could move as last drawn, for a test.
    pub static PAN_ROOM: std::cell::Cell<[bool; 4]> = const { std::cell::Cell::new([true; 4]) };
}

/// What `mode` shows, for its button's tooltip and the menu's.
pub fn mode_tooltip(mode: Mode) -> &'static str {
    if mode == Mode::SideBySide {
        "Compare both versions with linked zoom and pan"
    } else {
        "Align both versions at their top-left corner on one canvas"
    }
}

/// The image's usable minimum beneath the captions, before scaling: a fitted
/// image 64 px tall inside the 16 px margins [`layout`] keeps on each side.
/// A document's page, diagram or model keeps the same beneath its header's
/// line wherever the room holds one line above it, and otherwise gives way
/// for that one line, as the image does for its band
/// ([`crate::system_preview::header_ends`]).
pub const STAGE_MIN: f32 = 96.;

/// The side captions' row an image comparison draws beneath its toolbar, over
/// the row's rule: each side's name, then the control that opens it, as a
/// document's header has them, and its details beneath where they stay.
/// The name's line is as tall as the scaled 28 px control and the caption
/// keeps to its top, so both sides' names and details line up whether or not
/// a side offers the control. The `controls` share one form, on the names'
/// line; where the narrower room beside a name cannot hold them, the
/// comparison's toolbar holds both instead and the captions none.
pub struct Captions<'a> {
    pub names: [&'static str; 2],
    pub details: &'a [String; 2],
    pub kinds: [Details; 2],
    pub source: bool,
    pub controls: &'a [Option<(crate::system_preview::Target, crate::system_preview::Form)>; 2],
    /// The one line an absent side keeps beneath its name, whatever the
    /// dimensions: its two lines joined, or its short line.
    pub kept_lines: &'a [Option<String>; 2],
    /// Whether each side's [`Details::Kept`] line wraps past one line, or,
    /// for an absent side, stands for its sentences in its short line.
    pub kept_wraps: [bool; 2],
}

impl Captions<'_> {
    /// The row, with each side's `dimensions` beneath its name where they
    /// stay, and otherwise their words in the name's accessible name and its
    /// tooltip. A side without an image draws why beneath its name only
    /// where it is [`Details::Kept`]: whole beside the dimensions, and on one
    /// line ending in an ellipsis where they give way, its words in the
    /// name's accessible name and, where that line is cut, its tooltip.
    /// Where the side's line is `said` in the image's room, which reads it
    /// as static text, the name leaves it out; otherwise the name keeps it,
    /// in its accessible name and tooltip.
    pub fn build(
        &self,
        dimensions: bool,
        said: [bool; 2],
        p: &gitturtle_ui::appearance::Palette,
        cx: &App,
    ) -> Div {
        div()
            .flex()
            .border_b_1()
            .border_color(rgb(p.border))
            .children(
                [0, 1]
                    .into_iter()
                    .filter(|index| !self.source || *index == 1)
                    .map(|i| {
                        let (name, details) = (self.names[i], self.details[i].clone());
                        // Placed as a document's open control is
                        // (`Target::control`): where the comparison lies in
                        // a container that reveals its controls, the
                        // keyboard reveals it there with its ring.
                        let control = self.controls[i]
                            .as_ref()
                            .map(|(target, form)| target.control(*form, cx));
                        let kept = self.kinds[i] == Details::Kept;
                        let one_line_kept = self.kept_lines[i].is_some();
                        let (drawn, cut) = match self.kinds[i] {
                            Details::Dimensions => (dimensions, false),
                            Details::InItsPlace => (false, false),
                            Details::Kept => {
                                (true, (!dimensions || one_line_kept) && self.kept_wraps[i])
                            }
                        };
                        let hidden = ((!drawn && !said[i]) || cut).then(|| details.clone());
                        let read = if said[i] {
                            name.to_owned()
                        } else {
                            format!("{name}: {details}")
                        };
                        div()
                            .debug_selector(move || format!("image-side-caption-{i}"))
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .px_3()
                            .py_2()
                            .text_size(gitturtle_ui::appearance::ui_text(11.))
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .flex_wrap()
                                    .items_center()
                                    .content_start()
                                    .child(
                                        native_accessibility::static_text(
                                            div().id(("image-side-description", i)).debug_selector(
                                                move || format!("image-side-name-{i}"),
                                            ),
                                            read,
                                        )
                                        .min_h(gitturtle_ui::appearance::ui_size(28.))
                                        .flex()
                                        .items_center()
                                        .font_weight(FontWeight::MEDIUM)
                                        .when_some(hidden, |name, details| {
                                            name.tooltip(move |window, cx| {
                                                gpui_kit::component::tooltip::Tooltip::new(
                                                    details.clone(),
                                                )
                                                .build(window, cx)
                                            })
                                        })
                                        .child(name),
                                    )
                                    .children(control),
                            )
                            .when(drawn, |caption| {
                                caption.child(
                                    div()
                                        .debug_selector(move || format!("image-side-details-{i}"))
                                        .min_w_0()
                                        .text_color(rgb(p.muted))
                                        .when(kept && (!dimensions || one_line_kept), |line| {
                                            line.truncate()
                                        })
                                        .child({
                                            // A side that says why its image
                                            // could not be shown joins its
                                            // lines on the one line it keeps
                                            // once the dimensions give way.
                                            let line =
                                                self.kept_lines[i].clone().unwrap_or_else(|| {
                                                    if kept && !dimensions {
                                                        one_line(&details)
                                                    } else {
                                                        details
                                                    }
                                                });
                                            div()
                                                .debug_selector({
                                                    let line = line.clone();
                                                    move || {
                                                        format!("image-side-details-{i}: {line}")
                                                    }
                                                })
                                                .child(line)
                                        }),
                                )
                            })
                    }),
            )
    }
}

/// What the room beneath an image comparison's toolbar measures from, the
/// height aside: the width, the text sizes and font, and what the captions
/// and a click's band say and hold.
pub struct CaptionKey {
    pub line: gitturtle_ui::LineKey,
    /// The window's scale factor, to which layout snaps lengths.
    pub scale: u32,
    pub width: Pixels,
    pub names: [&'static str; 2],
    pub details: [String; 2],
    pub shorts: [Option<&'static str>; 2],
    pub kinds: [Details; 2],
    pub source: bool,
    /// The form of each side's open control where its caption holds one.
    pub controls: [Option<crate::system_preview::Form>; 2],
    /// Each side's short line in a click's band.
    pub briefs: [Option<String>; 2],
}

/// A [`CaptionKey`]'s fields as a frame has them, borrowed: compared with
/// the cached key in every frame, and made into one only where they differ.
pub struct CaptionInputs<'a> {
    pub line: gitturtle_ui::LineKey,
    pub scale: u32,
    pub width: Pixels,
    pub names: [&'static str; 2],
    pub details: &'a [String; 2],
    pub shorts: [Option<&'static str>; 2],
    pub kinds: [Details; 2],
    pub source: bool,
    pub controls: [Option<crate::system_preview::Form>; 2],
    pub briefs: [Option<&'a str>; 2],
}

impl CaptionInputs<'_> {
    /// Whether `key` was measured for these inputs.
    pub fn matches(&self, key: &CaptionKey) -> bool {
        key.line == self.line
            && key.scale == self.scale
            && key.width == self.width
            && key.names == self.names
            && key.details == *self.details
            && key.shorts == self.shorts
            && key.kinds == self.kinds
            && key.source == self.source
            && key.controls == self.controls
            && key
                .briefs
                .iter()
                .zip(self.briefs)
                .all(|(kept, brief)| kept.as_deref() == brief)
    }

    /// The owned key these inputs are measured for, made only where the
    /// cached key does not match them.
    pub fn key(&self) -> CaptionKey {
        #[cfg(any(any(test, feature = "test-support"), feature = "test-support"))]
        CAPTION_KEYS.set(CAPTION_KEYS.get() + 1);
        CaptionKey {
            line: self.line.clone(),
            scale: self.scale,
            width: self.width,
            names: self.names,
            details: self.details.clone(),
            shorts: self.shorts,
            kinds: self.kinds,
            source: self.source,
            controls: self.controls,
            briefs: self.briefs.map(|brief| brief.map(str::to_owned)),
        }
    }
}

/// The cell a comparison's state keeps its last measurement in.
type CaptionCache = std::rc::Rc<std::cell::RefCell<Option<(CaptionKey, std::rc::Rc<CaptionFit>)>>>;

/// What the room beneath an image comparison's toolbar measured for a
/// [`CaptionKey`]: the lines each side's band line wraps to, the line an
/// absent side keeps beneath its name and whether it wraps, the captions'
/// heights without and with their dimensions, and, where a side without an
/// image says why in its image's place, what it draws there in a room of
/// one line and of two.
pub struct CaptionFit {
    pub natural: [usize; 2],
    pub kept_lines: [Option<String>; 2],
    pub kept_wraps: [bool; 2],
    pub names: Pixels,
    pub dimensions: Pixels,
    pub empty: [Option<[InPlace; 2]>; 2],
}

/// What a side without an image draws where its image would be, in a room
/// of one line or of two, the most it takes there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InPlace {
    /// Whether its short line stands for its sentences, which do not hold
    /// that room whole ([`absent_short`]).
    pub short: bool,
    /// The lines drawn ([`clamped_lines`]).
    pub lines: Vec<String>,
    /// Whether they leave out any of its words, which its tooltip keeps.
    pub cut: bool,
}

impl InPlace {
    /// Side's reason `text` and any `short` line, laid out at `size` for a
    /// room of one line and of two, `room` wide: its sentences where they
    /// hold that room whole, otherwise its short line where it has one,
    /// broken after its colon where it does not fit one line
    /// ([`short_lines`]), on lines ending at word boundaries
    /// ([`clamped_lines`]). Each line is measured as its text element
    /// shapes it, a pixel inside `room`, which layout can round a side's
    /// padding into.
    pub fn measured(
        text: &str,
        short: Option<&str>,
        size: Pixels,
        room: Pixels,
        window: &Window,
    ) -> [Self; 2] {
        let room = room - px(1.);
        let style = window.text_style();
        let width = |line: &str| {
            window
                .text_system()
                .layout_line(line, size, &[style.to_run(line.len())], None)
                .width
        };
        let whole = word_lines(text, room, &width);
        let brief = short.map(|short| short_lines(short, room, &width));
        [1, 2].map(|most| {
            let (lines, cut) = clamped_lines(&whole, most, room, &width);
            match &brief {
                Some(brief) if cut => Self {
                    short: true,
                    lines: clamped_lines(brief, most, room, &width).0,
                    cut: true,
                },
                _ => Self {
                    short: false,
                    lines,
                    cut,
                },
            }
        })
    }
}

/// The ellipsis a line that leaves words out ends in.
const ELLIPSIS: &str = "…";

/// `text` wrapped at its spaces into lines no wider than `room`, as `width`
/// measures them, each of its own lines (split at `\n`) starting a line: a
/// line ends only between words, and a word wider than `room` takes a line
/// of its own. GPUI's wrapper breaks such a word wherever the line runs out
/// ("JP2-compati / ble").
pub fn word_lines(text: &str, room: Pixels, width: &impl Fn(&str) -> Pixels) -> Vec<String> {
    let mut lines = Vec::new();
    for sentence in text.split('\n') {
        let mut line = String::new();
        for word in sentence.split_whitespace() {
            if line.is_empty() {
                line.push_str(word);
                continue;
            }
            let longer = format!("{line} {word}");
            if width(&longer) <= room {
                line = longer;
            } else {
                lines.push(std::mem::replace(&mut line, word.to_owned()));
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines
}

/// A short line ([`absent_short`]) on the lines it takes `room` wide: one
/// where it fits whole, and otherwise broken after its colon, its label
/// ("No image:") ending the first line and its reason ("file added")
/// starting the next, each wrapped at its spaces ([`word_lines`]), so the
/// break is the line's own wherever the width falls. Wrapped where the line
/// ran out, it split the reason at 13 and 18 pt in a 461 × 490 window, "No
/// image: file / added". In a room of one line its label then ends in the
/// ellipsis ([`clamped_lines`]).
pub fn short_lines(short: &str, room: Pixels, width: &impl Fn(&str) -> Pixels) -> Vec<String> {
    let lines = word_lines(short, room, width);
    match short.split_once(": ") {
        Some((label, reason)) if lines.len() > 1 => {
            word_lines(&format!("{label}:\n{reason}"), room, width)
        }
        _ => lines,
    }
}

/// `lines` ([`word_lines`]) on at most `most` lines, and whether that leaves
/// out any of their words: all of them where they are that many and each
/// fits `room`; otherwise the lines before the last drawn, which is the
/// `most`th or the first wider than `room`, whole, and that line's most
/// words that fit whole beside an ellipsis. Words stay whole wherever they
/// can: where that line's first word fits a line alone but not beside the
/// ellipsis, the line before ends in it instead, its last words dropped
/// until it fits, so fewer lines are drawn. A word wider than `room`, which
/// no line holds whole even alone, is cut between grapheme clusters after
/// the whole lines before it and ends the text, since in an error that
/// word is usually the path or hash that matters; so is the last line's
/// first word where no line drawn holds a whole word beside the ellipsis.
pub fn clamped_lines(
    lines: &[String],
    most: usize,
    room: Pixels,
    width: &impl Fn(&str) -> Pixels,
) -> (Vec<String>, bool) {
    let most = most.max(1);
    let wide = lines.iter().position(|line| width(line) > room);
    let last = match wide {
        Some(wide) if wide < most => wide,
        _ if lines.len() > most => most - 1,
        _ => return (lines.to_vec(), false),
    };
    // A line's most words that fit whole beside the ellipsis.
    let beside = |line: &str| {
        let words: Vec<&str> = line.split(' ').collect();
        (1..=words.len())
            .rev()
            .map(|kept| ended(&words[..kept].join(" ")))
            .find(|line| width(line) <= room)
    };
    // A line wider than the room is one word no line holds whole: it is
    // cut where it stands rather than left out with its line.
    let (at, line) = (wide != Some(last))
        .then(|| {
            (0..=last)
                .rev()
                .find_map(|at| beside(&lines[at]).map(|line| (at, line)))
        })
        .flatten()
        .unwrap_or_else(|| {
            let word = lines[last].split(' ').next().unwrap_or_default();
            (last, cut_word(word, room, width))
        });
    let mut drawn = lines[..at].to_vec();
    drawn.push(line);
    (drawn, true)
}

/// `word`, which does not fit `room` whole beside an ellipsis, cut at the
/// longest prefix that does, or the ellipsis alone where none does. The
/// prefix ends between extended grapheme clusters, so a letter keeps its
/// combining marks and a ZWJ emoji sequence or a flag stays whole on one
/// side of the cut: cut between characters, "é" written as "e" and U+0301
/// could lose its accent and "👩‍💻" its laptop. A longer prefix is never
/// narrower, so a binary search of its boundaries finds that prefix in a
/// logarithmic number of layouts: a reason can hold a path, URL or hash
/// hundreds of characters long, which trying each prefix from the longest
/// laid out once per character.
pub fn cut_word(word: &str, room: Pixels, width: &impl Fn(&str) -> Pixels) -> String {
    use unicode_segmentation::UnicodeSegmentation as _;
    let ends: Vec<usize> = word
        .grapheme_indices(true)
        .map(|(end, _)| end)
        .filter(|&end| end > 0)
        .collect();
    let fitting = ends.partition_point(|&end| width(&ended(&word[..end])) <= room);
    fitting
        .checked_sub(1)
        .map_or_else(|| ELLIPSIS.to_owned(), |kept| ended(&word[..ends[kept]]))
}

/// `words` ending in the ellipsis, less the spaces and a clause's
/// punctuation (`.,;:`) they end in, which the ellipsis stands for, taken
/// as whole grapheme clusters (`text_cut::trim_end_clusters`): a cluster
/// that ends in a full stop but holds more, as a prepended mark and the
/// stop it joins do, stays whole. Other punctuation is part of a word, as
/// in "100%" and "C++".
pub fn ended(words: &str) -> String {
    let words = gitturtle_theme::text_cut::trim_end_clusters(words, |c| {
        c.is_whitespace() || ".,;:".contains(c)
    });
    format!("{words}{ELLIPSIS}")
}

#[cfg(any(any(test, feature = "test-support"), feature = "test-support"))]
thread_local! {
    /// How often the room beneath a toolbar has measured its captions.
    pub static CAPTION_FITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How often it has made an owned [`CaptionKey`].
    pub static CAPTION_KEYS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
thread_local! {
    /// What each side last drew in its image's place, where it drew there,
    /// for the rendered tests, which run on Linux.
    pub static IN_PLACE: std::cell::RefCell<[Option<InPlaceDrawn>; 2]> =
        const { std::cell::RefCell::new([None, None]) };
}

/// The lines a side drew in its image's place, and its tooltip's text where
/// they leave words out.
#[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
#[derive(Clone, Debug)]
pub struct InPlaceDrawn {
    pub lines: Vec<String>,
    pub tooltip: Option<String>,
}

/// What the line beneath a side's name says, and where it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Details {
    /// The image's dimensions: a label, which gives way before the image.
    Dimensions,
    /// Why the side has no image, said where its image would be (its half
    /// side by side, or a source image's room), not beneath its name.
    InItsPlace,
    /// Why the side has no image, beneath its name whatever the room, where
    /// the image has no room of its own for the side (Overlay, Wipe): whole
    /// beside the dimensions, and on one line where they give way.
    Kept,
}

/// The room beneath an image comparison's toolbar in the frame being drawn,
/// and what each part there takes, from which [`Beneath::fit`] chooses what
/// gives way.
#[derive(Clone, Copy)]
pub struct Beneath {
    /// The room beneath the toolbar, which the captions, the band, the image,
    /// its notes and Compare's footer share.
    pub room: Pixels,
    /// The captions' height, their rule included, with each side's name
    /// alone, but for a reason kept beneath it on one line.
    pub names: Pixels,
    /// The captions' height with each side's dimensions beneath its name,
    /// and a reason kept there whole.
    pub dimensions: Pixels,
    /// Compare's footer's height, where the comparison draws one.
    pub footer: Option<Pixels>,
    /// Both notes, on one line each.
    pub notes: Pixels,
    /// The band saying why a click opened nothing, and the most lines either
    /// side's line wraps to, where a click's answer is shown.
    pub band: Option<(BandLines, usize)>,
    /// The image's usable minimum.
    pub stage: Pixels,
}

/// What [`Beneath::fit`] chose for one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// Whether each side's dimensions stay beneath its name.
    pub dimensions: bool,
    /// Whether Compare's footer is drawn.
    pub footer: bool,
    /// The room beneath the captions, above the footer where it is drawn,
    /// which the band, the image and its notes share.
    pub below: Pixels,
    pub band_lines: usize,
    pub band_padded: bool,
    pub band_height: Pixels,
    /// Whether the image has at least a pixel beneath the band.
    pub image_shown: bool,
}

impl Beneath {
    /// Chooses what gives way, labels before content, in one order. A label
    /// whose words stay where it stood, in a tooltip, goes first: the notes'
    /// second lines (`note_lines`, from the room this leaves), then each
    /// side's dimensions, whose words stay in the name's tooltip and
    /// accessible name. Compare's footer, whose whole line the image's
    /// accessible description keeps, goes next, before the notes leave the
    /// image; its room goes to the image or a click's band, or to the
    /// captions where they alone do not fit above it, and its words to the
    /// drawn node among them ([`GitTurtle::render_image_comparison`]). The
    /// band saying why a click opened nothing shows every line where the
    /// image keeps its minimum beneath it and otherwise two; the dimensions
    /// do not count it, so a click's answer never moves the captions.
    pub fn fit(self) -> Fit {
        let band = |below: Pixels| {
            self.band.map_or((0, false, px(0.)), |(band, most)| {
                let (lines, padded) = band.fit(most, Some(below), self.stage);
                (lines, padded, band.height(lines, padded))
            })
        };
        let footer = self.footer.unwrap_or(px(0.));
        // The dimensions stay where the image keeps its minimum beneath the
        // captions with the footer drawn and the notes on a line each, and
        // where giving way would free no room, as where a side's reason
        // beneath its name is as tall as they are.
        let dimensions = self.dimensions <= self.names
            || self.room - footer - self.dimensions - self.notes >= self.stage;
        let captions = if dimensions {
            self.dimensions
        } else {
            self.names
        };
        let with_footer = self.room - footer - captions;
        let without = self.room - captions;
        // The footer gives way where the image, beneath the captions, any
        // band at its two-line cap and the notes on a line each, would keep
        // less than its minimum with the footer drawn. Its room goes to what
        // is drawn beneath the captions, the image or a click's band, whose
        // node keeps its words, and where the captions alone do not fit
        // above it, to the captions, which name the sides and hold their
        // open controls and then keep its words. It once stayed there, where
        // giving way drew no image, and ran past the preview's foot beneath
        // captions cut by the clip. A band that shows more than two lines
        // does so only above an image that keeps its minimum, so it never
        // pushes the footer out.
        let footer = self.footer.is_some() && {
            let capped = self
                .band
                .map_or(px(0.), |(band, most)| band.height(most.min(2), true));
            with_footer - capped - self.notes >= self.stage
        };
        let below = if footer { with_footer } else { without };
        let (band_lines, band_padded, band_height) = band(below);
        Fit {
            dimensions,
            footer,
            below,
            band_lines,
            band_padded,
            band_height,
            image_shown: below - band_height >= px(1.),
        }
    }
}

/// The lines of the band beneath an image comparison's captions, each `line`
/// tall, inside `padding` above and below and over its 1 px rule.
#[derive(Clone, Copy)]
pub struct BandLines {
    pub line: Pixels,
    pub padding: Pixels,
}

impl BandLines {
    /// The band's height on `lines` lines, `padded` or not, its rule included.
    pub fn height(self, lines: usize, padded: bool) -> Pixels {
        (if padded { self.padding } else { px(0.) }) + self.line * lines as f32 + px(1.)
    }

    /// How many lines the band takes for a line that wraps to `most` in the
    /// room `below` the captions, and whether it keeps its padding: every
    /// line where the image keeps `stage` beneath it, and otherwise two, so
    /// the image stays in view. Where the room holds less than that, the band
    /// gives up its padding, then whole lines, never ending inside one;
    /// before the room is laid out, every line.
    pub fn fit(self, most: usize, below: Option<Pixels>, stage: Pixels) -> (usize, bool) {
        let Some(below) = below else {
            return (most, true);
        };
        let mut lines = if below - self.height(most, true) >= stage {
            most
        } else {
            most.min(2)
        };
        let padded = self.height(lines, true) <= below;
        while lines > 1 && self.height(lines, padded) > below {
            lines -= 1;
        }
        (lines, padded)
    }
}

/// How many lines each of the comparison's notes takes in `room`, the height
/// the captions and any refusal's band leave the image and its notes: up to
/// `most` for a note that `wraps` (needs more than one line), the most that
/// leaves the image `stage` beneath both, and none, the notes leaving the
/// image their room, where even one line each would leave it less. Each line
/// is `line` tall and each note adds `pad`.
pub fn note_lines(
    room: Pixels,
    wraps: [bool; 2],
    most: usize,
    line: Pixels,
    pad: Pixels,
    stage: Pixels,
) -> usize {
    (1..=most)
        .rev()
        .find(|&lines| room - notes_height(wraps, lines, line, pad) >= stage)
        .unwrap_or(0)
}

/// The height both notes take on up to `lines` lines each, a note that
/// `wraps` taking them all and another one, each line `line` tall and each
/// note adding `pad`; none where they take no lines.
pub fn notes_height(wraps: [bool; 2], lines: usize, line: Pixels, pad: Pixels) -> Pixels {
    if lines == 0 {
        return px(0.);
    }
    wraps
        .iter()
        .map(|&wraps| line * if wraps { lines as f32 } else { 1. } + pad)
        .sum()
}

/// `text` laid out on one line at `size`, again only when it, the font or the
/// sizes change.
pub fn one_line_width(
    text: &str,
    cache: &'static std::thread::LocalKey<gitturtle_ui::TextWidth>,
    size: Pixels,
    window: &Window,
) -> Pixels {
    gitturtle_ui::cached_text_width(cache, text, window, || {
        gitturtle_ui::line_widths(&[(text, size)], window)
    })
}

/// What `count` counts, the lines `text` takes at `size` in `room`, again only when they or
/// the font change. A note that counted its lines in every frame built its phrases and
/// measured each of their runs again whenever the comparison drew, each frame of a playback
/// among them.
pub fn counted_lines(
    cache: &'static std::thread::LocalKey<LineCount>,
    text: &str,
    size: Pixels,
    room: Pixels,
    window: &Window,
    count: impl FnOnce() -> usize,
) -> usize {
    let key = gitturtle_ui::LineKey::current(window);
    cache.with(|cache| {
        let mut cache = cache.borrow_mut();
        match &*cache {
            Some((font, counted, at, within, lines))
                if *font == key && counted == text && *at == size && *within == room =>
            {
                *lines
            }
            _ => {
                let lines = count();
                *cache = Some((key, text.to_owned(), size, room, lines));
                lines
            }
        }
    })
}

/// A muted note of the comparison, `id`, in a column `width` wide, on up to
/// `lines` lines: whole where it fits them, wrapping inside its room, and
/// otherwise ending in an ellipsis at a character boundary on its last line,
/// its whole text in its tooltip as in its name. None where it takes no
/// lines, having left the image its room.
pub fn comparison_note(
    id: &'static str,
    text: String,
    lines: usize,
    caches: NoteCaches,
    width: Pixels,
    window: &Window,
    p: &gitturtle_ui::appearance::Palette,
) -> Option<native_accessibility::StaticText<Stateful<Div>>> {
    if lines == 0 {
        return None;
    }
    let size = gitturtle_ui::appearance::ui_text(10.);
    let room = width - window.rem_size() * 1.5;
    let one_line = one_line_width(&text, caches.line, size, window) <= room;
    // A note of " · "-separated phrases that wraps breaks between them, as every line of
    // phrases does, where its lines hold it that way; a line of phrases cannot end in an
    // ellipsis, so one that needs more lines stays the clamped text. Counted a device pixel
    // short of its room: layout rounds the note's padding to whole device pixels, so the
    // line's box can be that much narrower than `room`, and a note counted as fitting its
    // lines drew one more than it has, past the height its budget gave it.
    let phrase_room = room - px(1. / window.scale_factor());
    let by_phrase = !one_line
        && lines > 1
        && text.contains(" · ")
        && counted_lines(
            caches.phrase_lines,
            &text,
            size,
            phrase_room,
            window,
            || gitturtle_ui::phrase_line_count(&text, size, phrase_room, window),
        ) <= lines;
    let whole = one_line
        || by_phrase
        || (lines > 1
            && counted_lines(caches.wrapped_lines, &text, size, room, window, || {
                wrapped_lines(&text, size, room, window)
            }) <= lines);
    let tooltip = text.clone();
    Some(
        native_accessibility::static_text(
            div().id(id).debug_selector(move || id.into()),
            text.clone(),
        )
        .flex_shrink_0()
        .px_3()
        .py_1()
        .text_size(size)
        .text_color(rgb(p.muted))
        .when(!whole, |note| {
            note.tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
            })
        })
        .child(div().min_w_0().map(|line| {
            if by_phrase {
                line.child(gitturtle_ui::PhraseLine::new(id, text))
            } else if lines == 1 {
                line.truncate().child(text)
            } else {
                line.line_clamp(lines).text_ellipsis().child(text)
            }
        })),
    )
}

/// One line of text at `size` in the inherited interface font, as its text
/// element lays it out: the style's line height snapped to a device pixel.
pub fn text_line(size: Pixels, window: &Window) -> Pixels {
    window.pixel_snap(
        window
            .text_style()
            .line_height
            .to_pixels(size.into(), window.rem_size()),
    )
}

/// What a side's copy of its literal text is called, says in its tooltip
/// and names in its feedback: a pointer's text is the pointer; the label
/// and the feedback are the words a document's and a model's Copy pointer use.
pub fn literal_copy_words(
    side: &crate::types::ImageSide,
) -> (&'static str, &'static str, &'static str) {
    if side.literal_is_pointer() {
        (
            "Copy pointer",
            "Copy this Git LFS pointer's exact text",
            "LFS pointer",
        )
    } else {
        (
            "Copy source",
            "Copy the literal source bytes as UTF-8; rendered pixels never become a Git patch",
            "source",
        )
    }
}

/// A side's copy of an SVG's literal source in the comparison's row of
/// captured actions, for the side `heading` heads: drawn and named by
/// [`crate::system_preview::side_control_name`], "Before: Copy source" and
/// "After: Copy source", as the model's and a document's Copy source are
/// named, and "Copy source" for a side shown alone. The two share one row
/// rather than each side's caption, so the drawn label says its side too,
/// and the words drawn are the words named, which speech input says. It once was
/// drawn and named "Copy Before source", a second spelling of the side's
/// prefix kept apart from the one every other side's control takes.
pub fn literal_source_copy(
    mark: copy_feedback::Mark,
    heading: &str,
    label: &str,
    tooltip: &'static str,
    cx: &App,
) -> Button {
    copy_feedback::copy_button(
        mark,
        crate::system_preview::side_control_name(heading, label),
        tooltip,
        cx,
    )
}

#[cfg(test)]
mod tests {
    use super::{
        BandLines, Beneath, Drag, Pan, State, ToolbarForms, clamped_lines, cut_word, layout,
        note_lines, short_lines, source_geometry, word_lines,
    };
    use gpui_kit::{point, px};

    /// An absent side's short line takes one line where it fits whole, and
    /// otherwise breaks after its colon, its label then its reason, at
    /// whatever width: wrapped where the line ran out, it split the reason
    /// at 13 and 18 pt in a 461 × 490 window, "No image: file / added".
    /// Where its reason does not fit a line either, the reason wraps between
    /// words and two lines end in an ellipsis; in a room of one line the
    /// label ends in it. Every character here is 6 px wide.
    #[test]
    fn a_short_line_breaks_after_its_colon() {
        let width = |text: &str| px(6. * text.chars().count() as f32);
        let chars = |n: f32| px(6. * n);
        let added = "No image: file added";
        assert_eq!(short_lines(added, chars(20.), &width), [added]);
        assert_eq!(
            word_lines(added, chars(14.), &width),
            ["No image: file", "added"],
            "wrapped where the line runs out, the reason splits"
        );
        for room in [14., 12., 10.] {
            assert_eq!(
                short_lines(added, chars(room), &width),
                ["No image:", "file added"],
                "in a room of {room} characters"
            );
        }
        assert_eq!(
            short_lines("No image: file deleted", chars(18.), &width),
            ["No image:", "file deleted"]
        );
        let narrow = short_lines(added, chars(9.), &width);
        assert_eq!(narrow, ["No image:", "file", "added"]);
        assert_eq!(
            clamped_lines(&narrow, 2, chars(9.), &width),
            (vec!["No image:".to_owned(), "file…".to_owned()], true),
            "a reason no line holds whole ends the second line in an ellipsis"
        );
        assert_eq!(
            clamped_lines(
                &short_lines(added, chars(14.), &width),
                1,
                chars(14.),
                &width
            ),
            (vec!["No image…".to_owned()], true),
            "a room of one line"
        );
    }

    /// A reason in an image's place wraps only between words and takes at
    /// most the lines its room holds, two at most: the lines before its last
    /// whole, and the last ending in an ellipsis after the words that fit
    /// beside it. Only a word wider than the room, or one no line drawn
    /// holds whole beside an ellipsis, is cut inside
    /// (`an_ellipsis_ends_the_line_before_rather_than_cut_a_word`). GPUI's
    /// wrapper broke "JP2-compatible" and "32-million-pixel" wherever a line
    /// ran out. Every character here is 6 px wide, a room 11 characters.
    #[test]
    fn a_reason_in_the_images_place_keeps_whole_words_on_two_lines() {
        let width = |text: &str| px(6. * text.chars().count() as f32);
        let room = px(66.);
        let jpx = "This JPX file is not JP2-compatible and is not decoded on Linux";
        let lines = word_lines(jpx, room, &width);
        assert_eq!(
            lines,
            [
                "This JPX",
                "file is not",
                "JP2-compatible",
                "and is not",
                "decoded on",
                "Linux"
            ],
            "lines end between words, the wide word on its own"
        );
        assert_eq!(
            clamped_lines(&lines, 2, room, &width),
            (vec!["This JPX".to_owned(), "file is…".to_owned()], true),
            "two lines, the second ending in an ellipsis after whole words"
        );
        assert_eq!(
            clamped_lines(&lines, 1, room, &width),
            (vec!["This JPX…".to_owned()], true),
            "a room of one line"
        );
        // Whole where its lines are no more than the room's and each fits.
        let absent = "No image on this side\nThe file was added";
        let wide = px(6. * 21.);
        let lines = word_lines(absent, wide, &width);
        assert_eq!(lines, ["No image on this side", "The file was added"]);
        assert_eq!(
            clamped_lines(&lines, 2, wide, &width),
            (lines.clone(), false)
        );
        // A line's last word keeps no punctuation before the ellipsis.
        assert_eq!(
            clamped_lines(
                &word_lines("No image: file added", px(60.), &width),
                1,
                px(60.),
                &width
            ),
            (vec!["No image…".to_owned()], true)
        );
        // A word wider than the room, first on its line, is the only one cut
        // inside, and ends the reason there.
        let tiles = "32-million-pixel limit";
        let lines = word_lines(tiles, room, &width);
        assert_eq!(lines, ["32-million-pixel", "limit"]);
        assert_eq!(
            clamped_lines(&lines, 2, room, &width),
            (vec!["32-million…".to_owned()], true)
        );
        // Where not even its first character fits beside it, the ellipsis.
        assert_eq!(
            clamped_lines(&lines, 2, px(6.), &width),
            (vec!["…".to_owned()], true)
        );
    }

    /// Words stay whole wherever they can. Where the second line's first
    /// word fits a line whole but not beside the ellipsis, the first line
    /// ends in it instead, its last words dropped until it fits, so the
    /// reason takes one line: the ellipsis once followed part of that word
    /// ("compatibl…"), which the line held whole. A word wider than the
    /// room, which no line holds whole even alone, is cut after the whole
    /// lines before it and ends the text ("Error: / /very/long…"), since in
    /// an error that word is usually the path or hash that matters; so is
    /// the last line's word where no line drawn holds a whole word beside
    /// the ellipsis. Every character here is 6 px wide, a room 10
    /// characters unless said.
    #[test]
    fn an_ellipsis_ends_the_line_before_rather_than_cut_a_word() {
        let width = |text: &str| px(6. * text.chars().count() as f32);
        let room = px(60.);
        let two_lines =
            |text: &str| clamped_lines(&word_lines(text, room, &width), 2, room, &width);
        assert_eq!(
            word_lines("The JPX is compatible but not decoded", room, &width),
            ["The JPX is", "compatible", "but not", "decoded"]
        );
        assert_eq!(
            two_lines("The JPX is compatible but not decoded"),
            (vec!["The JPX…".to_owned()], true),
            "one line, ending after a whole word"
        );
        // A word wider than the room on the second line, which no line
        // holds whole even alone, is cut there after the first line, whole.
        assert_eq!(
            two_lines("The JPX is 32-million-pixel"),
            (vec!["The JPX is".to_owned(), "32-millio…".to_owned()], true)
        );
        // In a room of 11 characters.
        let wider = px(66.);
        assert_eq!(
            clamped_lines(
                &word_lines("Error: /very/long/path/to/image.png", wider, &width),
                2,
                wider,
                &width
            ),
            (vec!["Error:".to_owned(), "/very/long…".to_owned()], true),
            "the path is cut, not left out"
        );
        // Where the first line holds no whole word beside the ellipsis
        // either, the second line's word is cut, the first kept whole.
        assert_eq!(
            two_lines("compatible 0123456789 reason"),
            (vec!["compatible".to_owned(), "012345678…".to_owned()], true)
        );
        // Where the second line's words fit beside it, the ellipsis follows
        // the most of them.
        assert_eq!(
            two_lines("The JPX is not in a decodable form"),
            (vec!["The JPX is".to_owned(), "not in a…".to_owned()], true)
        );
    }

    /// A word cut inside is cut at the longest prefix that fits beside the
    /// ellipsis, found in a logarithmic number of layouts: a reason can hold
    /// a path, URL or hash hundreds of characters long, and trying each
    /// prefix from the longest laid a 200-character one out 192 times. Every
    /// character here is 6 px wide, a room 11 characters.
    #[test]
    fn a_long_word_is_cut_in_a_logarithmic_number_of_layouts() {
        let layouts = std::cell::Cell::new(0_usize);
        let width = |text: &str| {
            layouts.set(layouts.get() + 1);
            px(6. * text.chars().count() as f32)
        };
        let room = px(66.);
        let token = "0123456789abcdef".repeat(13)[..200].to_owned();
        let lines = word_lines(&token, room, &width);
        assert_eq!(lines, [token.as_str()]);
        layouts.set(0);
        assert_eq!(
            clamped_lines(&lines, 2, room, &width),
            (vec![format!("{}…", &token[..10])], true),
            "the longest prefix that fits beside the ellipsis"
        );
        // One layout to find the line wider than the room, which is cut
        // where it stands, and a binary search of its 199 boundaries.
        let logarithmic = 1 + (token.len() as f32).log2().ceil() as usize + 2;
        assert!(
            layouts.get() <= logarithmic,
            "{} layouts, more than {logarithmic}",
            layouts.get()
        );
        // The same prefix at every room.
        for characters in 1_usize..=12 {
            let room = px(6. * characters as f32);
            let kept = characters.saturating_sub(1);
            let cut = if kept == 0 {
                "…".to_owned()
            } else {
                format!("{}…", &token[..kept])
            };
            assert_eq!(
                clamped_lines(&lines, 1, room, &width),
                (vec![cut], true),
                "a room of {characters} characters"
            );
        }
    }

    /// A word is cut only between extended grapheme clusters, so at every
    /// room a letter keeps its combining marks and a ZWJ emoji sequence, a
    /// flag or a Hangul syllable of jamo stays whole on one side of the cut,
    /// the cut still the longest prefix of whole clusters that fits beside
    /// the ellipsis: cut between characters, "é" written as "e" and U+0301
    /// lost its accent and "👩‍💻" its laptop. Every character here is 6 px
    /// wide, so a cluster of several is wider than one. An ASCII word, whose
    /// clusters are its characters, cuts where it did
    /// (`a_long_word_is_cut_in_a_logarithmic_number_of_layouts`).
    #[test]
    fn a_cut_word_keeps_every_grapheme_cluster_whole() {
        use unicode_segmentation::UnicodeSegmentation as _;
        let width = |text: &str| px(6. * text.chars().count() as f32);
        let word = "e\u{301}a\u{30a}\u{323}x\u{1f469}\u{200d}\u{1f4bb}\u{1f1ef}\u{1f1f5}\
                    \u{1100}\u{1161}\u{11a8}z";
        let clusters: Vec<&str> = word.graphemes(true).collect();
        assert_eq!(clusters.len(), 7);
        for characters in 0..=word.chars().count() + 1 {
            let room = px(6. * characters as f32);
            let cut = cut_word(word, room, &width);
            let kept = cut.strip_suffix('…').expect("the cut ends in the ellipsis");
            let longest = (1..clusters.len())
                .rev()
                .map(|whole| clusters[..whole].concat())
                .find(|prefix| width(&format!("{prefix}…")) <= room)
                .unwrap_or_default();
            assert_eq!(
                kept, longest,
                "a room of {characters} characters keeps whole clusters"
            );
        }
    }

    /// Only a clause's punctuation and spaces give way to an ellipsis: a
    /// word's own, as in "100%" or "C++", is part of the word, which read
    /// "100…" and "C…" when every ASCII punctuation mark was trimmed. Every
    /// character here is 6 px wide.
    #[test]
    fn an_ellipsis_keeps_a_words_own_punctuation() {
        let width = |text: &str| px(6. * text.chars().count() as f32);
        let one_line = |text: &str, characters: f32| {
            let room = px(6. * characters);
            clamped_lines(&word_lines(text, room, &width), 1, room, &width)
        };
        assert_eq!(
            one_line("Shown at 100% of its size", 14.),
            (vec!["Shown at 100%…".to_owned()], true)
        );
        assert_eq!(
            one_line("Written in C++ and not decoded", 15.),
            (vec!["Written in C++…".to_owned()], true)
        );
        // A clause's punctuation, and the spaces before it, give way.
        for (text, room) in [
            ("Not decoded, the file is too large", 12.),
            ("Not decoded; the file is too large", 12.),
            ("Not decoded. The file is too large", 12.),
            ("Not decoded: the file is too large", 12.),
        ] {
            assert_eq!(
                one_line(text, room),
                (vec!["Not decoded…".to_owned()], true),
                "{text:?}"
            );
        }
    }

    /// A clause's punctuation gives way to the ellipsis as whole grapheme
    /// clusters: a full stop joined to the prepended mark before it, an
    /// Arabic number sign (U+0600), is one cluster with it, which trimming
    /// characters split, leaving the mark alone before the ellipsis. A word
    /// that ends in a letter with combining marks, a ZWJ emoji sequence or
    /// a flag keeps it whole before the stop that goes. Every character
    /// here is 6 px wide.
    #[test]
    fn an_ellipsis_trims_punctuation_by_whole_clusters() {
        let width = |text: &str| px(6. * text.chars().count() as f32);
        let room = px(6. * 12.);
        let text = "Number \u{600}. not decoded";
        assert_eq!(
            clamped_lines(&word_lines(text, room, &width), 1, room, &width),
            (vec!["Number \u{600}.…".to_owned()], true)
        );
        for (case, cluster) in gitturtle_theme::text_cut::test_support::CLUSTERS {
            assert_eq!(
                super::ended(&format!("Not {cluster}. ")),
                format!("Not {cluster}…"),
                "{case}"
            );
        }
    }

    /// As the room beneath the toolbar shrinks, labels give way in one order
    /// before the image gives up its minimum: the dimensions (their words in
    /// the name's tooltip), then Compare's footer (its line in the image's
    /// description), then the notes. Captions 40 px tall, 70 with their
    /// dimensions, a 24 px footer, notes 22 px each on one line, a 96 px
    /// minimum. Where the captions alone do not fit above the footer, it
    /// gives way to them.
    #[test]
    fn labels_beneath_an_image_give_way_in_one_order() {
        let beneath = |room: f32, band| Beneath {
            room: px(room),
            names: px(40.),
            dimensions: px(70.),
            footer: Some(px(24.)),
            notes: px(44.),
            band,
            stage: px(96.),
        };
        // Whether the notes, which fit one line, are drawn.
        let notes = |room: f32| {
            let fit = beneath(room, None).fit();
            note_lines(
                fit.below - fit.band_height,
                [false; 2],
                2,
                px(14.),
                px(8.),
                px(96.),
            ) > 0
        };
        // Everything fits: 70 + 24 + 44 + 96 = 234.
        let fit = beneath(234., None).fit();
        assert!(fit.dimensions && fit.footer && notes(234.));
        // The dimensions go first, where the notes would leave with them.
        let fit = beneath(233., None).fit();
        assert!(!fit.dimensions && fit.footer && notes(233.));
        // Then the footer, while the notes stay: 40 + 24 + 44 + 96 = 204.
        assert!(beneath(204., None).fit().footer);
        let fit = beneath(203., None).fit();
        assert!(!fit.footer && fit.below == px(163.) && notes(203.));
        // Then the notes: 40 + 44 + 96 = 180.
        assert!(notes(180.) && !notes(179.));
        // Once gone, a label stays gone as the room shrinks, down to the
        // room where even without the footer no pixel of the image is left
        // (41 px beneath 40 px of captions).
        let mut kept = (true, true, true);
        for half in (82..=600).rev() {
            let room = half as f32 / 2.;
            let fit = beneath(room, None).fit();
            let now = (fit.dimensions, fit.footer, notes(room));
            assert!(
                (now.0 <= kept.0) && (now.1 <= kept.1) && (now.2 <= kept.2),
                "{room}: {now:?} after {kept:?}"
            );
            assert!(fit.image_shown, "{room}: the image is drawn");
            kept = now;
        }
        // Where even without the footer no pixel of the image is left and no
        // band is shown, the captions alone do not fit above the footer,
        // which gives way to them; it once stayed there and ran past the
        // room's foot.
        for room in [40.5, 30., 20.] {
            let fit = beneath(room, None).fit();
            assert!(!fit.image_shown && !fit.footer, "{room}: {fit:?}");
        }
        // A band at two 14 px lines and its 8 px padding and rule, 37 px:
        // the footer gives its room to a click's answer even where that
        // leaves the image none, and to the image where it leaves a pixel.
        let band = Some((
            BandLines {
                line: px(14.),
                padding: px(8.),
            },
            2,
        ));
        let fit = beneath(77., band).fit();
        assert!(
            !fit.image_shown && !fit.footer && fit.band_lines == 2,
            "{fit:?}"
        );
        let fit = beneath(78., band).fit();
        assert!(fit.image_shown && !fit.footer, "{fit:?}");
        // A band whose line wraps to four lines counts at its two-line cap,
        // 37 px: beneath 70 px of captions and the 24 px footer, 190 px
        // keep the image its minimum with the capped band and the notes
        // (190 - 37 - 44 = 109), so the footer stays, and the band shows all
        // four lines, 65 px, above an image that keeps its minimum
        // (190 - 65 = 125). Counted whole, the band pushed the footer out
        // (190 - 65 - 44 = 81).
        let four = Some((
            BandLines {
                line: px(14.),
                padding: px(8.),
            },
            4,
        ));
        let fit = beneath(284., four).fit();
        assert!(
            fit.dimensions && fit.footer && fit.band_lines == 4 && fit.image_shown,
            "{fit:?}"
        );
        // Where even the capped band leaves the image less, it goes.
        let fit = beneath(284. - 14., four).fit();
        assert!(!fit.footer, "{fit:?}");
    }

    #[test]
    fn groups_that_fill_the_room_exactly_fit_it() {
        use super::ToolbarWidths;
        // At scale 1.2, modes 201 device pixels wide, a gap of 8 and zooms
        // of 61 fill a 270 device pixel room exactly; summed in f32 they
        // came to 225 px against a 224.99998 px room, so the form chosen
        // for that room came a device pixel late.
        let scale = 1.2_f32;
        let device = |pixels: f32| px(pixels / scale);
        let widths = ToolbarWidths {
            room: device(270.),
            gap: device(8.),
            modes: Some(device(201.)),
            zooms: [device(61.), device(61.)],
            pan: None,
            opens: None,
            adjust: None,
            scale,
        };
        assert!(widths.fits(device(61.)), "an exact fit fits");
        assert!(!widths.fits(device(62.)), "a device pixel more does not");
    }

    /// The pan never takes a toolbar row of its own, and each form changes at
    /// one width, so a wider toolbar is never less labelled: the zoom menu's
    /// own items, then a Pan menu, then labelled zooms, then the arrows
    /// beside them, each only where every group fits one row with it, the
    /// overlay's or the wipe's adjustment among them. The zooms' form is the
    /// same at Fit. Widths as at 13 pt in the test fonts: the modes 233, the
    /// zooms 191 labelled or 58.5 as their menu, the arrows 130, the Pan menu
    /// 51, the adjustment 230.
    #[test]
    fn the_pan_folds_before_it_takes_a_row() {
        use super::{Pan, ToolbarForms, ToolbarWidths};
        let widths = |room: f32, adjust: Option<f32>| ToolbarWidths {
            room: px(room),
            gap: px(6.5),
            modes: Some(px(233.)),
            zooms: [px(191.), px(58.5)],
            pan: Some([px(130.), px(51.)]),
            opens: None,
            adjust: adjust.map(px),
            scale: 2.,
        };
        let forms = |zooms_labelled, pan| ToolbarForms {
            zooms_labelled,
            pan: Some(pan),
        };
        // Side by side: the Pan menu from 355.5 px, the labelled zooms from
        // 488 and the arrows from 567.
        for (adjust, by) in [(None, 0.), (Some(230.), 236.5)] {
            let at = |room: f32| widths(room + by, adjust).forms(true);
            assert_eq!(at(355.), forms(false, Pan::InZoomMenu), "{adjust:?}");
            assert_eq!(at(355.5), forms(false, Pan::Menu), "{adjust:?}");
            assert_eq!(at(487.5), forms(false, Pan::Menu), "{adjust:?}");
            assert_eq!(at(488.), forms(true, Pan::Menu), "{adjust:?}");
            assert_eq!(at(567.), forms(true, Pan::Arrows), "{adjust:?}");
            assert_eq!(widths(1300., adjust).forms(false).pan, None);
        }
        let rank = |forms: ToolbarForms| {
            (
                forms.zooms_labelled,
                match forms.pan {
                    Some(Pan::Arrows) => 2,
                    Some(Pan::Menu) => 1,
                    _ => 0,
                },
            )
        };
        for adjust in [None, Some(230.)] {
            let mut last = (false, 0);
            for room in 150..1300 {
                let widths = widths(room as f32, adjust);
                let (fit, panned) = (widths.forms(false), widths.forms(true));
                assert_eq!(fit.zooms_labelled, panned.zooms_labelled, "{room}");
                let now = rank(panned);
                assert!(
                    now.0 >= last.0 && now.1 >= last.1,
                    "{room}: {panned:?}, less labelled than {last:?} a pixel narrower"
                );
                last = now;
                let zooms = px(if panned.zooms_labelled { 191. } else { 58.5 });
                let group = match panned.pan {
                    Some(Pan::Arrows) => zooms + px(6.5 + 130.),
                    Some(Pan::Menu) => zooms + px(6.5 + 51.),
                    _ => zooms,
                };
                assert!(
                    group == zooms || widths.fits(group),
                    "{room}: the pan {panned:?} lies beside the zooms only on one row"
                );
            }
        }
        // A source image does not pan: its zooms are labelled where they fit.
        let source = ToolbarWidths {
            modes: None,
            pan: None,
            ..widths(200., None)
        };
        assert_eq!(
            source.forms(true),
            ToolbarForms {
                zooms_labelled: true,
                pan: None
            }
        );
    }
    /// The zoom menu leads a row only past the room, and always as a source
    /// image's first group; never beside the Pan menu, which is chosen only
    /// where the whole row fits, nor labelled. Leading within a pixel of
    /// fitting, it took a row of its own at 13 pt in a 461 × 490 window,
    /// where in the bundled interface font the 157.25 px row fits the
    /// toolbar's 157.5 px.
    #[test]
    fn the_zoom_menu_leads_a_row_only_past_the_room() {
        let menu = ToolbarForms {
            zooms_labelled: false,
            pan: None,
        };
        let room = px(300.);
        assert!(menu.zooms_lead(false, px(300.5), room), "past the room");
        assert!(
            !menu.zooms_lead(false, px(300.), room),
            "a row as wide as the room"
        );
        assert!(
            !menu.zooms_lead(false, px(299.5), room),
            "within a pixel of filling it"
        );
        assert!(
            !menu.zooms_lead(false, px(157.25), px(157.5)),
            "13 pt in 461 × 490, in the bundled interface font"
        );
        assert!(
            menu.zooms_lead(true, px(10.), room),
            "a source's first group"
        );
        let in_zoom_menu = ToolbarForms {
            pan: Some(Pan::InZoomMenu),
            ..menu
        };
        assert!(in_zoom_menu.zooms_lead(false, px(300.5), room));
        assert!(!in_zoom_menu.zooms_lead(false, px(299.5), room));
        let pan_menu = ToolbarForms {
            pan: Some(Pan::Menu),
            ..menu
        };
        assert!(
            !pan_menu.zooms_lead(false, px(299.5), room),
            "beside the Pan menu, which the row holds"
        );
        let labelled = ToolbarForms {
            zooms_labelled: true,
            pan: None,
        };
        assert!(!labelled.zooms_lead(false, px(400.), room));
    }

    /// At 13 pt and scale 1.2, as Hyprland gives a panel it cannot set to
    /// 1.25, in a 461 × 490 window, the zoom menu leads a row of its own by
    /// the exact-fit rule, not a device pixel early. The widths below are
    /// inputs, not layout: a temporary probe measured them in the bundled
    /// interface font in that window, at that size and scale, and they are
    /// entered here as numbers, so this test pins the rule's arithmetic on
    /// them, the device-pixel sums (`on_device_pixel_at`) and the choice
    /// (`ToolbarForms::zooms_lead`). In device pixels the probe found the
    /// toolbar 212 wide and its 10 px padding drawn 12 a side, so its room
    /// is 188; the run is the mode menu's 113 (its widest choice laid out
    /// 65 px wide), less the 7 of the inset it gives back, the gap's 8 and
    /// the zoom menu's 75 (its widest choice 33 px): 189, one past the room.
    /// A window a pixel wider gives a 213 device pixel toolbar and a 189
    /// room, which the run fills exactly, and the zoom menu shares the
    /// modes' row. QA-89 saw the menu take its own row there and asked
    /// whether it wrapped a pixel early.
    #[test]
    fn at_13_pt_scale_1_2_in_461_px_the_zoom_menu_leads_one_device_pixel_past_the_room() {
        use super::on_device_pixel_at;
        let scale = 1.2_f32;
        let device = |pixels: f32| px(pixels / scale);
        // The run as `drawn_run` sums it, and the room as `drawn_room`
        // leaves it inside a toolbar `toolbar` device pixels wide.
        let run = on_device_pixel_at(device(113.) + device(-7.) + device(8.) + device(75.), scale);
        let room = |toolbar: f32| on_device_pixel_at(device(toolbar) - device(12.) * 2., scale);
        assert_eq!((run, room(212.)), (device(189.), device(188.)));
        // At Fit the toolbar draws the zoom menu with no pan beside it.
        let menu = ToolbarForms {
            zooms_labelled: false,
            pan: None,
        };
        assert!(
            menu.zooms_lead(false, run, room(212.)),
            "461 px: the run is a device pixel past the room"
        );
        assert!(
            !menu.zooms_lead(false, run, room(213.)),
            "462 px: the run fills the room exactly"
        );
    }

    /// The images can move back towards their start where they have left it,
    /// and further where they have room: a pan control that cannot move them
    /// is unavailable.
    #[test]
    fn pan_room_follows_the_pan_limits() {
        assert_eq!(
            super::pan_room([0., 0.], [200., 0.]),
            [false, true, false, false]
        );
        assert_eq!(
            super::pan_room([-80., 0.], [200., 300.]),
            [true, true, false, true]
        );
        assert_eq!(
            super::pan_room([-200., -300.], [200., 300.]),
            [true, false, true, false]
        );
    }
    /// The dimensions give way only where that frees room: overlaid, a side
    /// without an image keeps why beneath its name, as tall as the other
    /// side's dimensions, and hiding them left the captions as tall and the
    /// image no more room.
    #[test]
    fn dimensions_stay_where_giving_way_frees_nothing() {
        let beneath = |names: f32| Beneath {
            room: px(150.),
            names: px(names),
            dimensions: px(70.),
            footer: Some(px(24.)),
            notes: px(44.),
            band: None,
            stage: px(96.),
        };
        assert!(beneath(70.).fit().dimensions);
        assert!(!beneath(69.).fit().dimensions);
    }
    /// A side whose file is absent says it has no image and, on a second
    /// line, why: Before's file was added, After's deleted. A side whose
    /// image could not be shown says only why.
    #[test]
    fn an_absent_side_says_why_on_a_second_line() {
        let absent = crate::types::ImageSide {
            animation: None,
            captured: None,
            system_preview: None,
            literal_source: None,
            image: None,
            render: None,
            message: None,
            bytes: 0,
            lfs_pointer: None,
        };
        assert_eq!(
            [0, 1].map(|index| super::side_details(index, &absent)),
            [
                "No image on this side\nThe file was added",
                "No image on this side\nThe file was deleted",
            ]
        );
        assert_eq!(
            super::one_line(&super::side_details(1, &absent)),
            "No image on this side · The file was deleted"
        );
        // Where both lines cannot be drawn whole, one short line carries both.
        assert_eq!(
            [0, 1].map(|index| super::absent_short(index, &absent)),
            [Some("No image: file added"), Some("No image: file deleted")]
        );
        let unreadable = crate::types::ImageSide {
            message: Some("Could not read the image".into()),
            ..absent
        };
        assert_eq!(
            super::side_details(0, &unreadable),
            "Could not read the image"
        );
    }
    #[test]
    fn thumbnail_reduction_preserves_original_resize_and_absent_sides() {
        let g = source_geometry([Some([3200, 1600, 1600, 800]), Some([1600, 800, 1600, 800])]);
        assert_eq!(g.sizes, [[1600., 800.], [800., 400.]]);
        assert_eq!(g.source_scale, 0.5);
        let absent = source_geometry([None, Some([720, 440, 720, 440])]);
        assert_eq!(absent.sizes[0], [0., 0.]);
        assert_eq!(absent.extent, [720., 440.]);
    }
    /// The notes take two lines where the image keeps its minimum beneath
    /// them, one where only that does, and leave where even one would cost
    /// it; a note that fits one line never takes two.
    #[test]
    fn notes_give_their_lines_to_the_image_first() {
        let lines = |room: f32, wraps| note_lines(px(room), wraps, 2, px(14.), px(8.), px(96.));
        // Two lines each: 2 × (28 + 8) = 72 beneath a 96 px image.
        assert_eq!(lines(168., [true, true]), 2);
        assert_eq!(lines(167., [true, true]), 1);
        // One line each: 2 × (14 + 8) = 44.
        assert_eq!(lines(140., [true, true]), 1);
        assert_eq!(lines(139., [true, true]), 0);
        // Only the guidance wraps: 22 + 36 = 58 for two lines.
        assert_eq!(lines(154., [false, true]), 2);
        assert_eq!(lines(153., [false, true]), 1);
        assert_eq!(
            note_lines(px(500.), [true; 2], 1, px(14.), px(8.), px(96.)),
            1
        );
    }
    #[test]
    fn retained_image_state_never_revives_an_active_gesture() {
        let state = State {
            drag: Some(Drag::Pan(point(px(10.), px(10.)), [0., 0.])),
            pan: [-10., -20.],
            ..State::default()
        };
        let retained = state.clone();
        assert!(retained.drag.is_none());
        assert_eq!(retained.pan, state.pan);
    }
    #[test]
    fn shared_image_geometry_fits_without_upscaling_and_clamps_pan() {
        assert_eq!(layout([1000., 800.], [720., 440.], 0., [0., 0.]).0, 1.);
        let (scale, origin, maximum) = layout([500., 300.], [720., 440.], 2., [-9000., 90.]);
        assert_eq!(scale, 2.);
        assert_eq!(maximum, [940., 580.]);
        assert_eq!(origin, [-940., 0.]);
        let (scale, _, _) = layout([300., 200.], [1600., 800.], 0., [0., 0.]);
        assert!((scale - 268. / 1600.).abs() < 0.001);
    }
}
