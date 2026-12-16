//! Shared buttons, icons, compact control metadata, header controls, and
//! operation-refusal controls and test probes.

use crate::{appearance, in_frame, text_layout};
use gpui_kit::{
    component::{
        Disableable, Icon, Selectable, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
        tooltip::Tooltip,
    },
    prelude::FluentBuilder,
    *,
};
use std::{cell::RefCell, collections::HashMap};

/// The space beside a labelled compact Button's label, at the default
/// interface size: text beside or below such a Button that takes it lines up
/// with the Button's label.
pub const LABEL_INSET: f32 = 10.;

/// A compact Button's label size at the default interface size, which
/// [`button_frame`] sets.
pub const LABEL_TEXT: f32 = 12.;

/// The space beside an icon-only compact Button's 16 px icon, at the default
/// interface size: its 28 px square less the icon, halved.
pub const ICON_INSET: f32 = 6.;

/// The line height of an [`edge_button`]'s label, of its text size: looser
/// than a one-line Button's 1, so a wrapped label's lines keep their
/// ascenders and descenders apart, and tighter than the dialog's text, so
/// its lines read as one label.
pub const EDGE_LABEL_LINE: f32 = 1.25;

/// The space above and below an [`edge_button`]'s label at the default
/// interface size: on one line the 28 px frame [`button`] gives a Button
/// holds it, and each further line grows the frame by its line.
pub const EDGE_LABEL_PADDING: f32 = 6.;

/// The kit's own padding at a dialog's sides, which [`dialog_ghost_room`]
/// keeps where a ghost Button takes less.
const DIALOG_SIDE_PADDING: Pixels = px(16.);

/// Cancel's labels while a write runs and once it is cancelled. The header
/// keeps room for the wider and the labelled Cancel is drawn that wide, so
/// Cancel changing its label moves nothing.
pub const CANCEL_LABELS: [&str; 2] = ["Cancel operation", "Cancelling…"];

/// What a running write's progress reads once its Cancel was pressed, whose
/// first words, "Cancelling…", the review's footer keeps whole beside its
/// Cancel download where its line holds them, the rest ending in an ellipsis.
pub const CANCELLING_PROGRESS: &str = "Cancelling… Inspect the result before retrying.";

/// What the shared helpers draw for an icon's `symbol`, formatted once per
/// symbol ([`symbol_text`]).
#[derive(Clone)]
pub struct SymbolText {
    /// The icon's asset, `icons/<symbol>.svg`.
    pub path: SharedString,
    /// An icon-only control's name until its caller names it
    /// ([`button_frame`]): `<symbol> file path`.
    pub name: SharedString,
}

thread_local! {
    /// [`SymbolText`] for each symbol drawn, by symbol: the app's own icon
    /// names, a fixed set.
    pub static SYMBOL_TEXT: RefCell<HashMap<Box<str>, SymbolText>> = RefCell::new(HashMap::new());
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many times a symbol's text was formatted ([`symbol_text`]), for a
    /// test.
    pub static SYMBOL_TEXT_FORMATTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times a symbol's text was asked for, for a test.
    pub static SYMBOL_TEXT_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The accessible name each control of a compact layout was given since
    /// the map was last cleared, by debug selector
    /// (`compact_controls_carry_their_accessible_names`).
    pub static COMPACT_NAMES: RefCell<std::collections::BTreeMap<&'static str, &'static str>> =
        const { RefCell::new(std::collections::BTreeMap::new()) };
    /// [`COMPACT_NAMES`] for the names a compact control is given from what
    /// it shows, such as the Changes count (`compact_control_label`).
    pub static COMPACT_LABELS: RefCell<std::collections::BTreeMap<&'static str, SharedString>> =
        const { RefCell::new(std::collections::BTreeMap::new()) };
    /// The icon asset each control drew since the map was last cleared, by
    /// its element ID: the shared `button` helper's and the profile's
    /// (`note_control_icon`).
    pub static CONTROL_ICONS: RefCell<std::collections::BTreeMap<SharedString, SharedString>> =
        const { RefCell::new(std::collections::BTreeMap::new()) };
    /// The tooltip text each control was last drawn with, by its element ID,
    /// where a confirmation's word is only in its tooltip, as the branch
    /// picker's is (`note_control_tooltip`).
    pub static CONTROL_TOOLTIPS: RefCell<std::collections::BTreeMap<SharedString, String>> =
        const { RefCell::new(std::collections::BTreeMap::new()) };
    /// The labels [`widest_label_now`] last laid out, for a test to
    /// read what a width was measured from.
    static LAID_OUT_LABELS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// How many times a `WaitingTooltip` composed its reason text.
    pub static WAITING_TEXTS_FORMATTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What `read` takes from the text the shared helpers draw for `symbol`
/// ([`button`], [`button_frame`], [`control_icon`], [`icon`]), formatted the
/// first time the symbol is drawn and kept, so a frame at rest formats none
/// of it.
pub fn symbol_text<R>(symbol: &str, read: impl FnOnce(&SymbolText) -> R) -> R {
    #[cfg(any(test, feature = "test-support"))]
    SYMBOL_TEXT_LOOKUPS.set(SYMBOL_TEXT_LOOKUPS.get() + 1);
    SYMBOL_TEXT.with_borrow_mut(|kept| {
        if let Some(text) = kept.get(symbol) {
            return read(text);
        }
        #[cfg(any(test, feature = "test-support"))]
        SYMBOL_TEXT_FORMATTED.set(SYMBOL_TEXT_FORMATTED.get() + 1);
        let text = SymbolText {
            path: format!("icons/{symbol}.svg").into(),
            name: format!("{symbol} file path").into(),
        };
        read(kept.entry(symbol.into()).or_insert(text))
    })
}

/// The icon asset `symbol` names, `icons/<symbol>.svg` ([`symbol_text`]).
pub fn icon_path(symbol: &str) -> SharedString {
    symbol_text(symbol, |text| text.path.clone())
}

/// Empties [`SYMBOL_TEXT`], for a test that counts what it formats: a GPUI
/// test's seeds share the thread and its cache.
#[cfg(any(test, feature = "test-support"))]
pub fn forget_symbol_text() {
    SYMBOL_TEXT.with_borrow_mut(HashMap::clear);
}

pub fn icon(name: &str, dimension: f32, color: u32) -> Svg {
    svg()
        .path(icon_path(name))
        .size(px(dimension))
        .text_color(rgb(color))
        .flex_shrink_0()
}

pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    symbol: &str,
    active: bool,
) -> Button {
    let (id, label) = (id.into(), label.into());
    let path = (!symbol.is_empty()).then(|| icon_path(symbol));
    if let Some(path) = &path {
        // Only tests read the icon back.
        note_control_icon(&id, path);
    }
    let mut button = button_frame(id, &label, symbol, active);
    if !label.is_empty() {
        button = button.label(label);
    }
    if let Some(path) = path {
        button = button.icon(control_icon_at(path));
    }
    button
}

/// How far a ghost Button, a labelled control of the [`button`] helper,
/// transparent at rest, standing at a dialog's or a Settings card's text edge
/// stands its frame before that edge: its label inset, on the device pixel
/// layout places that padding on, so its content, its leading icon, else its
/// label, lands on the edge, its hover fill and focus ring spreading into the
/// padding before it (DESIGN.md, "One left edge").
pub fn ghost_pull(window: &Window) -> Pixels {
    window.pixel_snap(appearance::ui_size(LABEL_INSET))
}

/// A ghost Button with a label and no icon standing at a dialog's text edge,
/// drawn as the shared [`button`] helper draws it, whose label wraps rather
/// than run past the room its line gives it (DESIGN.md, "One left edge").
pub fn edge_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    let label = label.into();
    button_frame(id, &label, "", false)
        .h_auto()
        .min_h(appearance::ui_size(28.))
        .py(appearance::ui_size(EDGE_LABEL_PADDING))
        // The kit's Button keeps its width in a row; this one gives way to
        // the row's.
        .flex_shrink(1.)
        .accessibility_label(label.clone())
        .child(
            // It fills the frame, so a wrapped label's lines start at its
            // inset rather than centred in it.
            div()
                .flex_grow(1.)
                .min_w_0()
                .whitespace_normal()
                .line_height(relative(EDGE_LABEL_LINE))
                .child(label),
        )
}

/// A row of ghost Buttons at a dialog's text edge, wrapping onto lines of
/// their own where they do not fit beside each other: pulled before the
/// edge by their label inset ([`ghost_pull`]).
pub fn edge_row(window: &Window) -> Div {
    div().flex().flex_wrap().gap_2().ml(-ghost_pull(window))
}

/// The room a dialog's sides keep for such a Button: its pull and the room
/// its focus ring takes outside its frame, at least the kit's own 16 px,
/// rounded up to the device pixel.
pub fn dialog_ghost_room(window: &Window, cx: &App) -> Pixels {
    let scale = window.scale_factor();
    let room = (ghost_pull(window) + appearance::button_ring_room(cx)).max(DIALOG_SIDE_PADDING);
    // Less a rounding error's worth, so a room already on a device pixel stays
    // on it.
    px((f32::from(room) * scale - 0.01).ceil() / scale)
}

/// The compact frame [`button`] shares without content: 28 px high, with
/// 10 px of padding beside a label and a 6 px icon/label gap, or, when
/// `label` is empty, a 28 px square named after its `symbol` until the caller
/// names it.
pub fn button_frame(id: impl Into<ElementId>, label: &str, symbol: &str, active: bool) -> Button {
    let mut button = Button::new(id)
        .small()
        .with_variant(appearance::control_button_variant(active))
        .h(appearance::ui_size(28.))
        .min_w(appearance::ui_size(28.))
        .px(appearance::ui_size(if label.is_empty() {
            ICON_INSET
        } else {
            LABEL_INSET
        }))
        .gap(appearance::ui_size(6.))
        .rounded(appearance::ui_size(7.))
        .selected(active)
        .text_size(appearance::ui_text(LABEL_TEXT));
    if active {
        button = button.hover(appearance::control_selected_hover);
    }
    if label.is_empty() {
        button = button
            .w(appearance::ui_size(28.))
            .accessibility_label(symbol_text(symbol, |text| text.name.clone()));
    }
    button
}

/// The width [`button`] gives a labelled control with an icon, as layout
/// places it on this display's device pixels ([`placed_button_width`]).
pub fn labelled_button_width(
    label: &str,
    cache: &'static std::thread::LocalKey<text_layout::TextWidth>,
    window: &Window,
) -> Pixels {
    placed_button_width(label_text_width(label, cache, window), true, window)
}

/// `label` at a compact Button's 12 pt in whole pixels, laid out once per
/// font and size in `cache` ([`text_layout::line_widths`]).
pub fn label_text_width(
    label: &str,
    cache: &'static std::thread::LocalKey<text_layout::TextWidth>,
    window: &Window,
) -> Pixels {
    text_layout::cached_text_width(cache, label, window, || {
        text_layout::line_widths(&[(label, appearance::ui_text(LABEL_TEXT))], window)
    })
}

/// The width layout gives [`button`] reading a label `text` wide in whole
/// pixels ([`text_layout::line_widths`]), after its icon where `icon`, on
/// this display's device pixels.
pub fn placed_button_width(text: Pixels, icon: bool, window: &Window) -> Pixels {
    let snap = |length: Pixels| window.pixel_snap(length);
    let icon = if icon {
        snap(appearance::ui_size(16.)) + snap(appearance::ui_size(6.))
    } else {
        Pixels::ZERO
    };
    text_layout::on_device_pixel(
        (snap(appearance::ui_size(LABEL_INSET)) * 2.
            + icon
            + text_layout::laid_out_text_width(text, window))
        .max(snap(appearance::ui_size(28.))),
        window,
    )
}

/// The width [`button`] gives a control that reads one of `labels` without
/// an icon, at the widest of them, as layout places it on this display's
/// device pixels ([`placed_button_width`]).
pub fn text_button_width(
    labels: &[&str],
    cache: &'static std::thread::LocalKey<text_layout::TextWidth>,
    window: &Window,
) -> Pixels {
    placed_button_width(
        text_layout::cached_text_width(cache, &labels.join("\n"), window, || {
            widest_label_now(labels, window)
        }),
        false,
        window,
    )
}

/// A menu's trigger reading a label `text` wide in whole pixels
/// ([`text_layout::line_widths`]), as layout places it on this display's
/// device pixels.
pub fn placed_menu_width(text: Pixels, window: &Window) -> Pixels {
    text_layout::on_device_pixel(
        placed_button_width(text, false, window)
            + window.pixel_snap(appearance::ui_size(6.))
            + window.pixel_snap(window.rem_size() * 0.875),
        window,
    )
}

/// The labels [`widest_label_now`] last laid out.
#[cfg(any(test, feature = "test-support"))]
pub fn laid_out_labels() -> Vec<String> {
    LAID_OUT_LABELS.with_borrow(Clone::clone)
}

/// The widest of `labels` at a compact Button's 12 pt in whole pixels
/// ([`text_layout::line_widths`]), laid out now, for a caller that keeps it
/// itself and places it as it draws ([`placed_button_width`]).
pub fn widest_label_now(labels: &[&str], window: &Window) -> Pixels {
    #[cfg(any(test, feature = "test-support"))]
    LAID_OUT_LABELS.with_borrow_mut(|laid_out| {
        *laid_out = labels.iter().map(|label| (*label).to_owned()).collect();
    });
    labels
        .iter()
        .map(|label| text_layout::line_widths(&[(label, appearance::ui_text(LABEL_TEXT))], window))
        .fold(px(0.), Pixels::max)
}

/// A control's 16 px icon, `icons/<symbol>.svg`, tinted with its text.
pub fn control_icon(symbol: &str) -> Icon {
    control_icon_at(icon_path(symbol))
}

/// [`control_icon`] for the asset at `path`.
pub fn control_icon_at(path: SharedString) -> Icon {
    Icon::default().path(path).size(appearance::ui_size(16.))
}

/// [`compact_control_name`] for a `name` that changes with what the control
/// stands for, such as the Changes count or a Git action's target.
pub fn compact_control_label(
    control: Button,
    selector: &'static str,
    name: impl Into<SharedString>,
) -> Button {
    let name = name.into();
    note_compact_label(selector, &name);
    control.accessibility_label(name)
}

/// Notes `path`, an `icons/` asset, as the icon the control with element ID
/// `id` draws, for a test to read back (`CONTROL_ICONS`); outside tests it
/// does nothing.
pub fn note_control_icon(id: &ElementId, path: &str) {
    #[cfg(any(test, feature = "test-support"))]
    if let ElementId::Name(id) = id {
        CONTROL_ICONS.with(|icons| {
            icons
                .borrow_mut()
                .insert(id.clone(), path.to_owned().into())
        });
    }
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = (id, path);
}

/// `control` drawn with `tooltip`, noted under its element ID `id` as the
/// tooltip it is drawn with ([`note_control_tooltip`]): the value noted is
/// the one the control takes.
pub fn noted_tooltip(control: Button, id: &'static str, tooltip: SharedString) -> Button {
    note_control_tooltip(&id.into(), &tooltip);
    control.tooltip(tooltip)
}

/// Notes `tooltip` as the tooltip text the control with element ID `id` is
/// drawn with, for a test to read back (`CONTROL_TOOLTIPS`); outside tests
/// it does nothing.
pub fn note_control_tooltip(id: &ElementId, tooltip: &str) {
    #[cfg(any(test, feature = "test-support"))]
    if let ElementId::Name(id) = id {
        CONTROL_TOOLTIPS
            .with(|tooltips| tooltips.borrow_mut().insert(id.clone(), tooltip.to_owned()));
    }
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = (id, tooltip);
}

/// Notes `name` as the accessible name the compact form of the element whose
/// debug selector is `selector` was given, for a test to read back
/// (`COMPACT_LABELS`); outside tests it does nothing.
pub fn note_compact_label(selector: &'static str, name: &SharedString) {
    #[cfg(any(test, feature = "test-support"))]
    COMPACT_LABELS.with(|names| names.borrow_mut().insert(selector, name.clone()));
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = (selector, name);
}

/// `control` named `name` for assistive technology: a control that a compact
/// layout draws without its visible label. `selector` is its debug selector,
/// by which a test reads the name back.
pub fn compact_control_name(control: Button, selector: &'static str, name: &'static str) -> Button {
    #[cfg(any(test, feature = "test-support"))]
    COMPACT_NAMES.with(|names| names.borrow_mut().insert(selector, name));
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = selector;
    control.accessibility_label(name)
}

/// Why a control a running write refuses is unavailable, in its tooltip once
/// it looks busy and in the command palette's and the Linux Main Menu's row.
pub const BUSY_REASON: &str = "Wait for the current Git operation to finish";

/// `control` as a busy spell leaves it: while `refused`, its own handler or
/// `write_from` refuses a press at once, and assistive technology hears it
/// unavailable at once with it, while it takes the disabled look only where
/// `dimmed`.
pub fn refusing(
    control: Button,
    key: impl FnOnce() -> String,
    refused: bool,
    dimmed: bool,
) -> Button {
    #[cfg(any(test, feature = "test-support"))]
    refusals::record(key(), refused || dimmed, dimmed);
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = key;
    control
        .disabled(dimmed)
        .accessibility_disabled(refused || dimmed)
}

/// `control` with `tooltip` as its text, drawn as the kit draws a text
/// tooltip, for a control the rows being prepared refuse (`rows_wait`):
/// its text is drawn as `‹key›/tooltip/‹text›`, so a test reads the tooltip
/// shown under the pointer.
pub fn waiting_tooltip(control: Button, key: &'static str, tooltip: String) -> Button {
    let tooltip = SharedString::from(tooltip);
    control.tooltip_view(move |window, cx| {
        let text = tooltip.clone();
        Tooltip::element(move |_, _| {
            let probe = text.clone();
            div()
                .debug_selector(move || format!("{key}/tooltip/{probe}"))
                .child(text.clone())
        })
        .build(window, cx)
    })
}

/// A tooltip saying `text`, drawn as the kit draws a text tooltip, its text
/// drawn as `‹key›/tooltip/‹text›`, so a test reads the one shown under the
/// pointer.
pub fn text_tooltip(
    key: SharedString,
    text: SharedString,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    Tooltip::element(move |_, _| {
        let (key, probe) = (key.clone(), text.clone());
        div()
            .debug_selector(move || format!("{key}/tooltip/{probe}"))
            .child(text.clone())
    })
    .build(window, cx)
}

/// What a control that waits for a running write says in its tooltip.
pub struct WaitingTooltip {
    /// What it is, which leads the tooltip.
    pub name: SharedString,
    /// Its shortcut, which ends the tooltip.
    pub shortcut: Option<SharedString>,
    /// Whether it looks refused, which adds why.
    pub dimmed: bool,
}

impl WaitingTooltip {
    /// The name, `reason` while it looks refused, then the shortcut.
    pub fn text(&self, reason: &str) -> SharedString {
        #[cfg(any(test, feature = "test-support"))]
        WAITING_TEXTS_FORMATTED.with(|formatted| formatted.set(formatted.get() + 1));
        self.compose(reason)
    }

    /// [`Self::text`]'s formatting, uncounted, as a test reads what a
    /// control was built with (`refusals::tooltip`).
    pub fn compose(&self, reason: &str) -> SharedString {
        let mut text = self.name.to_string();
        if self.dimmed {
            text.push_str(" · ");
            text.push_str(reason);
        }
        if let Some(shortcut) = &self.shortcut {
            text.push_str(" · ");
            text.push_str(shortcut);
        }
        text.into()
    }
}

/// `input`, which a busy spell leaves `refused`: it takes no edit and is
/// announced read-only at once, and takes the disabled look only where
/// `dimmed`, as [`refusing`] has a control.
pub fn refusing_input(
    input: Input,
    key: impl FnOnce() -> String,
    refused: bool,
    dimmed: bool,
) -> Input {
    #[cfg(any(test, feature = "test-support"))]
    refusals::record(key(), refused || dimmed, dimmed);
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = key;
    input.disabled(dimmed).readonly(refused || dimmed)
}

/// What [`refusing`] last gave each control, for tests: the test platform
/// builds no accessibility tree.
#[cfg(any(test, feature = "test-support"))]
pub mod refusals {
    use std::{cell::RefCell, collections::HashMap};

    /// Whether a control is announced unavailable, and whether it looks it.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Refusal {
        pub announced: bool,
        pub dimmed: bool,
    }

    /// What a control the rows being prepared refuse was last built
    /// saying: the name of its own, if any, and its tooltip.
    pub type Waiting = (Option<gpui_kit::SharedString>, Option<String>);

    thread_local! {
        static LAST: RefCell<HashMap<String, Refusal>> = Default::default();
        static TOOLTIPS: RefCell<HashMap<String, (super::WaitingTooltip, &'static str)>> =
            Default::default();
        static WAITING: RefCell<HashMap<&'static str, Waiting>> = Default::default();
    }

    pub fn record_waiting(
        key: &'static str,
        name: Option<gpui_kit::SharedString>,
        tooltip: Option<String>,
    ) {
        WAITING.with(|last| last.borrow_mut().insert(key, (name, tooltip)));
    }

    /// What the control `key` was last built saying ([`Waiting`]).
    pub fn waiting(key: &str) -> Option<Waiting> {
        WAITING.with(|last| last.borrow().get(key).cloned())
    }

    pub fn record(key: String, announced: bool, dimmed: bool) {
        LAST.with(|last| last.borrow_mut().insert(key, Refusal { announced, dimmed }));
    }

    /// Records the parts the control `key` was built with, its tooltip and
    /// the reason it gives, which `tooltip` formats as a test reads it.
    pub fn record_tooltip(key: String, tooltip: super::WaitingTooltip, reason: &'static str) {
        TOOLTIPS.with(|last| last.borrow_mut().insert(key, (tooltip, reason)));
    }

    /// What the control `key` was last built with.
    pub fn get(key: &str) -> Option<Refusal> {
        LAST.with(|last| last.borrow().get(key).copied())
    }

    /// The tooltip the control `key` was last built with.
    pub fn tooltip(key: &str) -> Option<gpui_kit::SharedString> {
        TOOLTIPS
            .with(|last| (last.borrow().get(key)).map(|(tooltip, reason)| tooltip.compose(reason)))
    }

    /// Forgets every control, so only those built after it are found.
    pub fn forget() {
        LAST.with(|last| last.borrow_mut().clear());
        TOOLTIPS.with(|last| last.borrow_mut().clear());
    }
}

/// How an open control is drawn on its line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Its icon and its label, where the line has room for both.
    Labelled,
    /// Its icon alone in the compact frame's 28 px square, scaled, where the
    /// label does not fit: the content beside it keeps its place and the
    /// action becomes an icon rather than being cut at its column's edge.
    /// Its tooltip and accessible name lead with the label.
    Icon,
}

impl Form {
    /// The form of a control whose labelled form is `labelled` wide on a
    /// line that leaves it `room`: labelled where that fits, and otherwise
    /// its icon.
    pub fn fitting(labelled: Pixels, room: Pixels) -> Self {
        if labelled <= room {
            Self::Labelled
        } else {
            Self::Icon
        }
    }
}

/// A header control whose form adapts between labelled, optional short label,
/// and icon-only as `room` narrows.
pub struct HeaderControl {
    id: ElementId,
    selector: String,
    reading: SharedString,
    name: SharedString,
    icon: &'static str,
    widest: Pixels,
    short: Option<(SharedString, Pixels)>,
    labelled_icon: bool,
    menu: Option<SharedString>,
    /// A toggle's state ([`HeaderControl::toggle`]).
    on: Option<bool>,
    /// The labels a toggle's form was measured at, for a test.
    #[cfg(any(test, feature = "test-support"))]
    measured: Vec<String>,
}

thread_local! {
    /// Each toggle's wider reading laid out in whole pixels, by its
    /// readings.
    static TOGGLE_WIDTHS: RefCell<
        std::collections::BTreeMap<[&'static str; 2], (text_layout::LineKey, Pixels)>,
    > = const { RefCell::new(std::collections::BTreeMap::new()) };
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The labels each toggle's width in [`TOGGLE_WIDTHS`] was laid out
    /// from, as the measure itself recorded them, by its readings.
    static TOGGLE_MEASURED: RefCell<
        std::collections::BTreeMap<[&'static str; 2], Vec<String>>,
    > = const { RefCell::new(std::collections::BTreeMap::new()) };
}

/// How a [`HeaderControl`] was last drawn, for a test to read back by its
/// debug selector.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawnControl {
    /// "labelled", "short" or "icon".
    pub form: &'static str,
    /// What it reads, empty where it draws its icon alone.
    pub shows: String,
    /// The icon it draws, if any.
    pub icon: Option<&'static str>,
    pub tooltip: Option<String>,
    pub name: String,
    /// The labels a toggle's form was measured at, as its measure laid
    /// them out; none for a control that is not a toggle.
    pub measured: Vec<String>,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Each [`HeaderControl`] as it was last drawn, by debug selector.
    pub static DRAWN_CONTROLS: RefCell<std::collections::BTreeMap<String, DrawnControl>> =
        const { RefCell::new(std::collections::BTreeMap::new()) };
}

impl HeaderControl {
    /// The control `id`, found by tests as `selector`, reading `reading`
    /// labelled and named `name` in every form, whose labelled form is
    /// `widest` wide at its widest reading, as layout places it on this
    /// display's device pixels ([`placed_button_width`]), and whose
    /// icon is `icon`.
    pub fn new(
        id: impl Into<ElementId>,
        selector: String,
        reading: impl Into<SharedString>,
        name: impl Into<SharedString>,
        icon: &'static str,
        widest: Pixels,
    ) -> Self {
        Self {
            id: id.into(),
            selector,
            reading: reading.into(),
            name: name.into(),
            icon,
            widest,
            short: None,
            labelled_icon: false,
            menu: None,
            on: None,
            #[cfg(any(test, feature = "test-support"))]
            measured: Vec::new(),
        }
    }

    /// The toggle `id`, found by tests as `selector` and named `name` in
    /// every form, that reads `readings[1]` while `on` and `readings[0]`
    /// otherwise, drawn selected and announced toggled while on, whose icon
    /// is `icon`. Its form is measured at both readings, so a click never
    /// changes it.
    pub fn toggle(
        id: impl Into<ElementId>,
        selector: String,
        readings: [&'static str; 2],
        name: impl Into<SharedString>,
        icon: &'static str,
        on: bool,
        window: &Window,
    ) -> Self {
        let key = text_layout::LineKey::current(window);
        let text = TOGGLE_WIDTHS.with(|widths| {
            let mut widths = widths.borrow_mut();
            match widths.get(&readings) {
                Some((laid_out, text)) if *laid_out == key => *text,
                _ => {
                    let text = widest_label_now(&readings, window);
                    // What the measure laid out, which a test reads back.
                    #[cfg(any(test, feature = "test-support"))]
                    TOGGLE_MEASURED
                        .with_borrow_mut(|measured| measured.insert(readings, laid_out_labels()));
                    widths.insert(readings, (key, text));
                    text
                }
            }
        });
        // Placed on this display's device pixels as it is drawn, so its
        // label is never cut ([`Self::button`]).
        let widest = placed_button_width(text, false, window);
        Self {
            on: Some(on),
            #[cfg(any(test, feature = "test-support"))]
            measured: TOGGLE_MEASURED
                .with_borrow(|measured| measured.get(&readings).cloned().unwrap_or_default()),
            ..Self::new(id, selector, readings[usize::from(on)], name, icon, widest)
        }
    }

    /// Its labelled form `widest` wide, its readings' widest as layout
    /// places it on this display's device pixels ([`placed_button_width`]).
    pub fn placed(mut self, widest: Pixels) -> Self {
        self.widest = widest;
        self
    }

    /// Labelled, it draws its icon before its label, as Read page text does.
    pub fn labelled_with_icon(mut self) -> Self {
        self.labelled_icon = true;
        self
    }

    /// Where its labelled form does not fit, it reads `reading`, `widest`
    /// wide at its widest, if that fits, before it becomes its icon.
    pub fn short(mut self, reading: impl Into<SharedString>, widest: Pixels) -> Self {
        self.short = Some((reading.into(), widest));
        self
    }

    /// A menu's trigger: labelled with a caret and `choices` in its tooltip,
    /// which follow its reading there in its other forms.
    pub fn menu(mut self, choices: impl Into<SharedString>) -> Self {
        self.menu = Some(choices.into());
        self
    }

    /// The control in the form a line `room` wide holds, as wide as that
    /// form's widest reading whatever it reads now; its icon keeps its
    /// square.
    pub fn button(self, room: Pixels) -> Button {
        let labelled = Form::fitting(self.widest, room) == Form::Labelled;
        let short = self
            .short
            .filter(|(_, widest)| !labelled && *widest <= room);
        let width = match &short {
            _ if labelled => Some(self.widest),
            Some((_, widest)) => Some(*widest),
            None => None,
        };
        let (shows, icon) = match short {
            _ if labelled => (
                self.reading.clone(),
                self.labelled_icon.then_some(self.icon),
            ),
            Some((short, _)) => (short, None),
            None => (SharedString::default(), Some(self.icon)),
        };
        let tooltip = match &self.menu {
            choices if labelled => choices.clone(),
            Some(choices) => Some(format!("{} · {choices}", self.reading).into()),
            None => Some(self.reading.clone()),
        };
        // Tests read each frame's form where the control is drawn
        // (`in_frame::probed`).
        let part = match (labelled, icon) {
            (true, _) => "header-control/labelled",
            (false, None) => "header-control/short",
            (false, Some(_)) => "header-control/icon",
        };
        #[cfg(any(test, feature = "test-support"))]
        DRAWN_CONTROLS.with(|drawn| {
            drawn.borrow_mut().insert(
                self.selector.clone(),
                DrawnControl {
                    form: part.strip_prefix("header-control/").unwrap_or(part),
                    shows: shows.to_string(),
                    icon,
                    tooltip: tooltip.as_ref().map(ToString::to_string),
                    name: self.name.to_string(),
                    measured: self.measured.clone(),
                },
            )
        });
        let selector = self.selector;
        let button = button(
            self.id,
            shows,
            icon.unwrap_or_default(),
            self.on == Some(true),
        )
        .when(labelled && self.menu.is_some(), |button| {
            button.dropdown_caret(true)
        })
        .when_some(self.on, |button, on| button.toggled(on))
        .when_some(width, |button, width| button.w(width))
        .when_some(tooltip, |button, tooltip| button.tooltip(tooltip))
        .debug_selector(move || selector)
        .accessibility_label(self.name);
        in_frame::probed(button, part)
    }
}

/// Physical activation keys gated by [`OncePerPressLatch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivationKey {
    Enter,
    Space,
}

impl ActivationKey {
    fn from_key(key: &str) -> Option<Self> {
        match key {
            "enter" => Some(Self::Enter),
            "space" => Some(Self::Space),
            _ => None,
        }
    }
}

/// Reusable once-per-physical-press latch for Enter/Space button activation.
///
/// Suppresses OS-flagged held repeats (`KeyDownEvent::is_held`), unflagged
/// synthetic repeats without an intervening `KeyUpEvent` (X11), and modified
/// chords (`Cmd+Enter`, `Ctrl+Space`, etc.). Call [`Self::reset`] on focus-out
/// or window deactivation so a lost `KeyUpEvent` can never stick the latch.
/// For window-wide Enter suppression across dialog open/close transitions,
/// pair with `gpui_kit::base::enter_press_is_repeat(window, cx)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OncePerPressLatch {
    enter_down: bool,
    space_down: bool,
}

impl OncePerPressLatch {
    /// Records an unmodified physical `Enter` or `Space` press and returns
    /// `Some(key)` once until the matching [`Self::on_key_up`] or [`Self::reset`].
    #[must_use]
    pub fn on_key_down(&mut self, event: &KeyDownEvent) -> Option<ActivationKey> {
        if event.keystroke.modifiers.modified() {
            return None;
        }
        let key = ActivationKey::from_key(event.keystroke.key.as_str())?;
        let slot = match key {
            ActivationKey::Enter => &mut self.enter_down,
            ActivationKey::Space => &mut self.space_down,
        };
        if event.is_held || *slot {
            return None;
        }
        *slot = true;
        Some(key)
    }

    /// Releases the latch for `Enter` or `Space` on `KeyUpEvent`, returning
    /// `true` if that key was latched.
    pub fn on_key_up(&mut self, event: &KeyUpEvent) -> bool {
        let Some(key) = ActivationKey::from_key(event.keystroke.key.as_str()) else {
            return false;
        };
        let slot = match key {
            ActivationKey::Enter => &mut self.enter_down,
            ActivationKey::Space => &mut self.space_down,
        };
        std::mem::replace(slot, false)
    }

    /// Clears all latched keys (call on `on_focus_out` or window deactivation
    /// so a press whose key-up lands elsewhere never swallows the next press).
    pub fn reset(&mut self) {
        self.enter_down = false;
        self.space_down = false;
    }

    /// Whether either `Enter` or `Space` is currently latched.
    #[must_use]
    pub fn is_latched(&self) -> bool {
        self.enter_down || self.space_down
    }
}

#[cfg(test)]
mod once_per_press_tests {
    use super::*;
    use core::prelude::v1::test;
    use gpui_kit::{Context, Render, TestAppContext};

    fn down(key: &'static str, is_held: bool) -> KeyDownEvent {
        KeyDownEvent {
            keystroke: Keystroke::parse(key).expect("static keystroke"),
            is_held,
            prefer_character_input: false,
        }
    }

    fn up(key: &'static str) -> KeyUpEvent {
        KeyUpEvent {
            keystroke: Keystroke::parse(key).expect("static keystroke"),
        }
    }

    #[test]
    fn suppresses_held_and_x11_synthetic_repeats_and_rearms_on_key_up() {
        let mut latch = OncePerPressLatch::default();
        // A held repeat arriving before any press on this control must not activate or stick the latch.
        assert_eq!(latch.on_key_down(&down("enter", true)), None);
        assert!(!latch.is_latched());

        assert_eq!(
            latch.on_key_down(&down("enter", false)),
            Some(ActivationKey::Enter)
        );
        assert!(latch.is_latched());
        assert_eq!(latch.on_key_down(&down("enter", true)), None);
        // X11 synthetic repeat delivers is_held: false without an intervening KeyUp.
        assert_eq!(latch.on_key_down(&down("enter", false)), None);
        // Space stays independent while Enter is held.
        assert_eq!(
            latch.on_key_down(&down("space", false)),
            Some(ActivationKey::Space)
        );
        assert_eq!(latch.on_key_down(&down("space", false)), None);

        // Non-activation keys neither fire nor clear latched keys.
        for other in ["escape", "tab", "a"] {
            assert_eq!(latch.on_key_down(&down(other, false)), None, "{other}");
            assert!(!latch.on_key_up(&up(other)), "{other}");
        }
        assert!(latch.is_latched());

        assert!(latch.on_key_up(&up("enter")));
        assert!(!latch.on_key_up(&up("enter")));
        assert!(latch.is_latched(), "space remains latched");
        assert_eq!(
            latch.on_key_down(&down("enter", false)),
            Some(ActivationKey::Enter)
        );
        // Releasing with a modifier held must still clear the latch so it cannot stick.
        assert!(latch.on_key_up(&up("shift-enter")));
        assert!(latch.on_key_up(&up("cmd-space")));
        assert!(!latch.is_latched());
    }

    #[test]
    fn rejects_modified_chords_and_clears_on_focus_out_reset() {
        let mut latch = OncePerPressLatch::default();
        for chord in ["cmd-enter", "ctrl-enter", "shift-space", "alt-enter"] {
            assert_eq!(latch.on_key_down(&down(chord, false)), None, "{chord}");
        }
        assert!(!latch.is_latched());

        // Focus lost while Enter is down: reset prevents permanently swallowing the next press.
        assert_eq!(
            latch.on_key_down(&down("enter", false)),
            Some(ActivationKey::Enter)
        );
        latch.reset();
        assert!(!latch.is_latched());
        assert_eq!(
            latch.on_key_down(&down("enter", false)),
            Some(ActivationKey::Enter)
        );
    }

    struct LatchHarness {
        primary: gpui_kit::FocusHandle,
        other: gpui_kit::FocusHandle,
        latch: OncePerPressLatch,
        activations: usize,
        _focus_sub: gpui_kit::Subscription,
    }

    impl Render for LatchHarness {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            gpui_kit::div()
                .child(
                    gpui_kit::div()
                        .id("primary")
                        .track_focus(&self.primary)
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, _| {
                            if this.latch.on_key_down(event).is_some() {
                                this.activations += 1;
                            }
                        }))
                        .on_key_up(cx.listener(|this, event: &KeyUpEvent, _, _| {
                            this.latch.on_key_up(event);
                        })),
                )
                .child(gpui_kit::div().id("other").track_focus(&self.other))
        }
    }

    #[gpui_kit::test]
    fn gpui_focus_out_resets_latch_so_returning_press_activates(cx: &mut TestAppContext) {
        let (view, vcx) = cx.add_window_view(|window, cx| {
            let primary = cx.focus_handle();
            let other = cx.focus_handle();
            let focus_sub =
                cx.on_focus_out(&primary, window, |this: &mut LatchHarness, _, _, _| {
                    this.latch.reset();
                });
            LatchHarness {
                primary,
                other,
                latch: OncePerPressLatch::default(),
                activations: 0,
                _focus_sub: focus_sub,
            }
        });
        let (primary, other) = view.read_with(vcx, |v, _| (v.primary.clone(), v.other.clone()));
        vcx.update(|window, cx| {
            window.activate_window();
            window.focus(&primary, cx);
        });
        crate::test_support::draw(vcx);

        // Press Enter, then receive OS held repeat and X11 unflagged repeat without KeyUp.
        vcx.simulate_event(down("enter", false));
        vcx.simulate_event(down("enter", true));
        vcx.simulate_event(down("enter", false));
        assert_eq!(view.read_with(vcx, |v, _| v.activations), 1);
        assert!(view.read_with(vcx, |v, _| v.latch.is_latched()));

        // Move focus away before KeyUp arrives; on_focus_out clears the latch.
        vcx.update(|window, cx| window.focus(&other, cx));
        crate::test_support::draw(vcx);
        assert!(!view.read_with(vcx, |v, _| v.latch.is_latched()));

        // Return focus and press Enter again: must activate immediately rather than sticking.
        vcx.update(|window, cx| window.focus(&primary, cx));
        crate::test_support::draw(vcx);
        vcx.simulate_event(down("enter", false));
        vcx.simulate_event(up("enter"));
        assert_eq!(view.read_with(vcx, |v, _| v.activations), 2);
        assert!(!view.read_with(vcx, |v, _| v.latch.is_latched()));
    }
}
