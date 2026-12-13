//! Contextual file-history lineage, region/toolbar layout decisions, and
//! GPUI panel rendering.

use crate::host::{FileHistoryHost, FileHistoryView, empty, rescale_list_scroll, short_oid};
use gitturtle_core::{FileHistoryEntry, FileHistoryPage};
use gitturtle_preview_ui::image_compare::{
    on_device_pixel, text_line as preview_text_line, wrapped_lines,
};
use gitturtle_ui::a11y::{self as native_accessibility};
use gitturtle_ui::appearance::{self, palette};
use gitturtle_ui::controls::{button, compact_control_name, placed_button_width};
use gitturtle_ui::copy_feedback;
use gitturtle_ui::focus_reveal::{FocusReveal, Trigger};
use gitturtle_ui::scroll_cue::{AN_END, ScrollCue, Surface};
use gitturtle_ui::text_layout::{
    LineKey, TextWidth, cached_text_width, cached_width, laid_out_text_width, line_widths,
    shaped_width,
};
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Copy as InputCopy;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{self, prelude::*, *};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation as _;

pub const PAGE_SIZE: usize = 100;

/// Matches `gitturtle_recovery_ui::commit_message::MESSAGE_SHARE`.
pub const MESSAGE_SHARE: f32 = 0.45;

/// The id File History's message panel is revealed under as one region
/// (`FocusReveal::region`).
pub const MESSAGE_REGION: &str = "file-history-message";

/// A failed page's message: the region that scrolls it, a Tab stop while it
/// does, that stop's name, and the message's static text.
pub const ERROR_REGION: &str = "file-history-error";
pub const ERROR_LABEL: &str = "Page unavailable";
pub const ERROR_TEXT: &str = "file-history-error-text";
pub const RETRY_PAGE: &str = "retry-file-history";

/// The panel's title, at the header's 12 pt semibold.
pub const TITLE: &str = "File history";
/// Close's label where it keeps one.
pub const CLOSE_LABEL: &str = "Back";
/// Close's accessible name in every form.
pub const CLOSE_NAME: &str = "Close file history and restore previous view";
/// Close's tooltip where it keeps only its icon: its label, then its name.
pub const CLOSE_TOOLTIP: &str = "Back · Close file history and restore previous view";
/// Newer page's label, and its name and tooltip where it keeps only its icon.
pub const NEWER_PAGE: &str = "Newer page";
/// Older page's, as Newer page's.
pub const OLDER_PAGE: &str = "Older page";

/// The note beneath the anchor's line, which wraps in the header's room.
pub const FOLLOWS: &str = "Follows renames and the first parent of each merge.";

thread_local! {
    static TITLE_WIDTH: std::cell::RefCell<Option<(LineKey, Pixels)>> =
        const { std::cell::RefCell::new(None) };
    static CLOSE_LABEL_WIDTH: std::cell::RefCell<Option<(LineKey, Pixels)>> =
        const { std::cell::RefCell::new(None) };
    /// The wider of Newer page's and Older page's labels.
    static PAGE_LABEL_WIDTH: std::cell::RefCell<Option<(LineKey, Pixels)>> =
        const { std::cell::RefCell::new(None) };
    /// The anchor's line, "From ‹hash› · first-parent lineage", as one line.
    static FROM_WIDTH: TextWidth = const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many times File History's panel decided its toolbar and
    /// `Regions` from its rows rather than taking its last decision
    /// (`RegionsInputs`).
    pub static REGIONS_DECIDED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Empties the panel's kept widths, for a test that counts what the panel lays out.
#[cfg(any(test, feature = "test-support"))]
pub fn forget_text() {
    for cache in [&TITLE_WIDTH, &CLOSE_LABEL_WIDTH, &PAGE_LABEL_WIDTH] {
        cache.with_borrow_mut(|width| *width = None);
    }
    FROM_WIDTH.with_borrow_mut(|width| *width = None);
}

/// Grapheme-bounded summary of a commit subject/author (`<= 512` bytes).
pub fn summary(text: &str) -> String {
    let end = text.floor_char_boundary(512.min(text.len()));
    if end == text.len() {
        text.to_owned()
    } else {
        let end = text[..end]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(index, _)| index);
        format!("{}…", &text[..end])
    }
}

/// The least heights of File History's parts, so the content stays whole
/// first (DESIGN.md's responsive order).
pub struct PanelLeast {
    pub header: Pixels,
    pub body: Pixels,
    pub failure: Pixels,
    pub error_line: Pixels,
    pub row: Pixels,
    pub footer: Pixels,
}

impl PanelLeast {
    /// The least heights for a panel whose message panel, where a revision
    /// is shown, keeps at least `message`.
    pub fn of(message: Option<Pixels>, failed: bool, window: &Window) -> Self {
        let rem = window.rem_size();
        let edge = ScrollCue::divider_height(window) + rem * 1.5;
        let line = |size: f32| {
            window
                .text_style()
                .line_height
                .to_pixels(appearance::ui_text(size).into(), rem)
        };
        let row = appearance::ui_size(68.);
        let error_line = text_line(11., window);
        let failure = if failed {
            rem * 1.5 + error_line + appearance::ui_size(28.)
        } else {
            px(0.)
        };
        let below = failure + row;
        let body = if let Some(least) = message {
            (least + below).max(below / (1. - MESSAGE_SHARE))
        } else {
            below
        };
        Self {
            header: edge + appearance::ui_size(28.),
            body,
            failure,
            error_line,
            row,
            footer: edge + line(10.),
        }
    }

    pub fn total(&self) -> Pixels {
        self.header + self.body + self.footer
    }

    pub fn shares(&self, tall: Pixels, header: Pixels, footer: Pixels) -> [Pixels; 2] {
        let bases = [header, footer];
        let least = [self.header, self.footer];
        let most = [tall * 0.30, tall * 0.25];
        let clamp = |part: usize, height: Pixels| height.min(most[part]).max(least[part]);
        let hypothetical = [clamp(0, header), clamp(1, footer)];
        if hypothetical[0] + hypothetical[1] + self.body <= tall {
            return hypothetical;
        }
        let mut target = hypothetical;
        let mut frozen = [header < hypothetical[0], footer < hypothetical[1]];
        while frozen.contains(&false) {
            let mut free = tall - self.body;
            let mut scaled = 0.;
            for part in 0..2 {
                if frozen[part] {
                    free -= target[part];
                } else {
                    free -= bases[part];
                    scaled += f32::from(bases[part]);
                }
            }
            let mut violations = [Pixels::ZERO; 2];
            for part in (0..2).filter(|part| !frozen[*part]) {
                let wanted = if scaled > 0. {
                    bases[part] - free.abs() * (f32::from(bases[part]) / scaled)
                } else {
                    bases[part]
                };
                target[part] = clamp(part, wanted);
                violations[part] = target[part] - wanted;
            }
            let violation = violations[0] + violations[1];
            for part in 0..2 {
                if frozen[part] {
                    continue;
                }
                frozen[part] = if violation > Pixels::ZERO {
                    violations[part] > Pixels::ZERO
                } else if violation < Pixels::ZERO {
                    violations[part] < Pixels::ZERO
                } else {
                    true
                };
            }
        }
        target
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Regions {
    pub header: Pixels,
    pub footer: Pixels,
    pub body: Pixels,
    pub header_scrolls: bool,
    pub footer_scrolls: bool,
    pub page_labels: bool,
}

impl Regions {
    pub fn hold_more_than(&self, other: &Self) -> bool {
        (other.header_scrolls && self.header > other.header + SETTLED)
            || (other.footer_scrolls && self.footer > other.footer + SETTLED)
    }
}

#[derive(Clone, PartialEq)]
pub struct RegionsInputs {
    pub width: Pixels,
    pub tall: Pixels,
    pub pinned: bool,
    pub line: LineKey,
    pub line_height: DefiniteLength,
    pub scale: u32,
    pub anchor: String,
    pub status: String,
    pub revision: Option<usize>,
    pub shown: bool,
    pub failed: bool,
}

impl RegionsInputs {
    pub fn of(
        lineage: &Lineage,
        width: Pixels,
        tall: Pixels,
        pinned: bool,
        window: &Window,
    ) -> Self {
        Self {
            width,
            tall,
            pinned,
            line: LineKey::current(window),
            line_height: LineKey::line_height(window),
            scale: window.scale_factor().to_bits(),
            anchor: lineage.anchor_line(),
            status: lineage.status(),
            revision: lineage.selected.map(|index| lineage.offset + index + 1),
            shown: lineage.entry().is_some(),
            failed: lineage.error.is_some(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarSlot {
    Whole,
    WholeIcons,
    Gutter,
    GutterIcons,
}

#[derive(Clone, Copy, Debug)]
pub struct ToolbarMetrics {
    pub room: Pixels,
    pub revision_message_least: Pixels,
}

#[derive(Clone, Copy, Debug)]
pub struct PanelFrame {
    pub width: Pixels,
    pub tall: Pixels,
    pub pinned: bool,
}

pub struct Decided {
    pub inputs: RegionsInputs,
    pub slot: ToolbarSlot,
    pub metrics: ToolbarMetrics,
    pub regions: Regions,
}

pub struct Rows {
    pub header: Pixels,
    pub labelled: Option<Pixels>,
    pub icons: Pixels,
    pub scale: f32,
}

impl Rows {
    pub fn measure(lineage: &Lineage, room: Pixels, window: &Window) -> Self {
        let status = text_line(10., window) * wrapped(lineage.status(), 10., room, window);
        Self {
            header: file_history_header_height(lineage, &lineage.anchor_line(), room, window),
            labelled: page_labels_fit(room, window)
                .then(|| file_history_footer_height(status, true, room, window)),
            icons: file_history_footer_height(status, false, room, window),
            scale: window.scale_factor(),
        }
    }

    pub fn regions(&self, least: &PanelLeast, tall: Pixels) -> Regions {
        let icons = self.beside_footer(least, tall, self.icons, false);
        match self
            .labelled
            .map(|labelled| self.beside_footer(least, tall, labelled, true))
        {
            Some(labelled)
                if !labelled.footer_scrolls
                    && (!labelled.header_scrolls
                        || Regions {
                            page_labels: false,
                            ..labelled
                        } == icons) =>
            {
                labelled
            }
            _ => icons,
        }
    }

    fn beside_footer(
        &self,
        least: &PanelLeast,
        tall: Pixels,
        footer: Pixels,
        labels: bool,
    ) -> Regions {
        let scale = self.scale;
        let room = (least.total() <= tall).then(|| tall - laid_out(least.body, scale));
        let beside = |other: Pixels| room.map(|room| room - other);
        let shares = least.shares(tall, self.header, footer);
        let (footer, footer_scrolls, most) = match held_at(footer, shares[1], None, scale) {
            Some(footer) => (footer, false, footer),
            None => (
                scrolled_in(footer, shares[1], beside(laid_out(shares[0], scale)), scale),
                true,
                holds(shares[1], scale),
            ),
        };
        let (header, header_scrolls) = match held_at(self.header, shares[0], beside(most), scale) {
            Some(header) => (header, false),
            None => (
                scrolled_in(self.header, shares[0], beside(footer), scale),
                true,
            ),
        };
        Regions {
            header,
            footer,
            body: (tall - header - footer).max(least.body),
            header_scrolls,
            footer_scrolls,
            page_labels: labels,
        }
    }
}

pub const SETTLED: Pixels = px(0.01);

pub fn up(length: Pixels, scale: f32) -> Pixels {
    px((f32::from(length - SETTLED) * scale).ceil() / scale)
}

pub fn down(length: Pixels, scale: f32) -> Pixels {
    px((f32::from(length + SETTLED) * scale).floor() / scale)
}

fn held_at(rows: Pixels, share: Pixels, room: Option<Pixels>, scale: f32) -> Option<Pixels> {
    let height = up(rows, scale);
    let fits =
        height <= up(share, scale) + SETTLED || height <= laid_out(share, scale) + AN_END + SETTLED;
    let given = room.is_none_or(|room| height <= room + SETTLED);
    (fits && given).then_some(height)
}

fn holds(share: Pixels, scale: f32) -> Pixels {
    up(share, scale).max(down(laid_out(share, scale) + AN_END, scale))
}

fn scrolled_in(rows: Pixels, share: Pixels, room: Option<Pixels>, scale: f32) -> Pixels {
    let shows = px((f32::from(rows - AN_END - SETTLED) * scale).floor() / scale);
    let height = laid_out(share, scale).min(shows);
    room.map_or(height, |room| height.min(down(room, scale)))
}

pub fn laid_out(length: Pixels, scale: f32) -> Pixels {
    let device = f32::from(length) * scale;
    px((device.abs() - 0.5).ceil().copysign(device) / scale)
}

pub fn text_line(size: f32, window: &Window) -> Pixels {
    preview_text_line(appearance::ui_text(size), window)
}

pub fn wrapped(text: impl Into<SharedString>, size: f32, room: Pixels, window: &Window) -> f32 {
    wrapped_lines(text, appearance::ui_text(size), room, window).clamp(1, 64) as f32
}

fn wrapped_rows(
    items: &[(Pixels, Result<Pixels, &str>)],
    room: Pixels,
    gap: Pixels,
    window: &Window,
) -> Pixels {
    let mut rows: Vec<Pixels> = Vec::new();
    let mut used: Option<Pixels> = None;
    for &(width, height) in items {
        let beside =
            used.filter(|used| on_device_pixel(*used + gap + width, window) <= room + SETTLED);
        let (start, left) = match beside {
            Some(used) => (used + gap, room - used - gap),
            None => (Pixels::ZERO, room),
        };
        let height = match height {
            Ok(height) => height,
            Err(text) => text_line(10., window) * wrapped(text, 10., left, window),
        };
        match (beside, rows.last_mut()) {
            (Some(_), Some(row)) => *row = (*row).max(height),
            _ => rows.push(height),
        }
        used = Some(start + width);
    }
    rows.iter()
        .copied()
        .fold(Pixels::ZERO, |sum, row| sum + row)
        + gap * rows.len().saturating_sub(1) as f32
}

fn labelled_width(label: &str, window: &Window) -> Pixels {
    placed_button_width(
        line_widths(&[(label, appearance::ui_text(12.))], window),
        false,
        window,
    )
}

fn file_history_header_height(
    lineage: &Lineage,
    from: &str,
    room: Pixels,
    window: &Window,
) -> Pixels {
    let snap = |length: Pixels| window.pixel_snap(length);
    let rem = window.rem_size();
    let (pad, gap) = (snap(rem * 0.75), snap(rem * 0.5));
    let square = snap(appearance::ui_size(28.));
    let line = |size: f32| text_line(size, window);
    let from_line = laid_out_text_width(
        line_widths(&[(from, appearance::ui_text(10.))], window),
        window,
    );
    let from_row = if from_line > room {
        line(10.) * wrapped(from, 10., room, window) + gap + square
    } else {
        wrapped_rows(
            &[(from_line, Ok(line(10.))), (square, Ok(square))],
            room,
            gap,
            window,
        )
    };
    let revision = lineage.selected.map_or(String::new(), |index| {
        format!("Revision {}", lineage.offset + index + 1)
    });
    let number = laid_out_text_width(
        line_widths(&[(&revision, appearance::ui_text(10.))], window),
        window,
    );
    let revision_row = wrapped_rows(
        &[
            (labelled_width("Newer", window), Ok(square)),
            (labelled_width("Older", window), Ok(square)),
            (number, Err(revision.as_str())),
        ],
        room,
        gap,
        window,
    );
    pad + square.max(line(12.))
        + gap
        + line(12.)
        + gap
        + from_row
        + gap
        + line(10.) * wrapped(SharedString::new_static(FOLLOWS), 10., room, window)
        + gap
        + revision_row
        + pad
        + ScrollCue::divider_height(window)
}

fn file_history_footer_height(
    status: Pixels,
    labels: bool,
    room: Pixels,
    window: &Window,
) -> Pixels {
    let snap = |length: Pixels| window.pixel_snap(length);
    let rem = window.rem_size();
    let (pad, gap) = (snap(rem * 0.75), snap(rem * 0.5));
    let square = snap(appearance::ui_size(28.));
    let width = |label: &str| {
        if labels {
            labelled_width(label, window)
        } else {
            square
        }
    };
    pad + status
        + gap
        + wrapped_rows(
            &[
                (width(NEWER_PAGE), Ok(square)),
                (width(OLDER_PAGE), Ok(square)),
            ],
            room,
            gap,
            window,
        )
        + pad
        + ScrollCue::divider_height(window)
}

pub fn page_labels_fit(room: Pixels, window: &Window) -> bool {
    let key = LineKey::current(window);
    let scale = window.scale_factor();
    let label = cached_width(&PAGE_LABEL_WIDTH, &key, || {
        [NEWER_PAGE, OLDER_PAGE]
            .map(|label| line_widths(&[(label, appearance::ui_text(12.))], window))
            .into_iter()
            .fold(Pixels::ZERO, Pixels::max)
    });
    let labelled = appearance::ui_size(20.) + label;
    px((f32::from(labelled) * scale).ceil() / scale) <= room
}

pub fn failure_error_scrolls(
    text: Pixels,
    least: &PanelLeast,
    body: Pixels,
    message: Pixels,
    window: &Window,
) -> bool {
    let snap = |length: Pixels| window.pixel_snap(length);
    let edges = snap(window.rem_size() * 0.5) * 3.;
    let retry = snap(appearance::ui_size(28.));
    let cap = px(100.);
    let scale = window.scale_factor();
    let round = |device: f32| (device.abs() - 0.5).ceil().copysign(device);
    let tall = round(f32::from(body) * scale);
    let start = if (message - body * MESSAGE_SHARE).abs() <= SETTLED {
        tall * MESSAGE_SHARE
    } else {
        round(f32::from(message) * scale)
    };
    let share = px((round(start + tall * 0.35) - round(start)) / scale);
    let notice = (edges + text.min(cap) + retry)
        .min(share)
        .min(body - snap(message) - snap(least.row))
        .max(snap(least.failure));
    text > (notice - edges - retry).min(cap).max(least.error_line) + SETTLED
}

pub fn error_text_height(error: &str, room: Pixels, window: &Window) -> Pixels {
    let line = text_line(11., window);
    let height = error.split('\n').fold(Pixels::ZERO, |height, paragraph| {
        height + line * wrapped(paragraph.to_owned(), 11., room, window)
    });
    let scale = window.scale_factor();
    px((f32::from(height) * scale).ceil() / scale)
}

#[derive(Clone)]
pub struct Reveals {
    pub panel: FocusReveal,
    pub header: FocusReveal,
    pub failure: FocusReveal,
    pub footer: FocusReveal,
}

impl Default for Reveals {
    fn default() -> Self {
        let keyboard = || FocusReveal::new(Trigger::Keyboard);
        Self {
            panel: keyboard(),
            header: keyboard(),
            failure: keyboard(),
            footer: keyboard(),
        }
    }
}

impl Reveals {
    pub fn track(
        &self,
        region: &FocusReveal,
        id: &'static str,
        button: Button,
        room: Pixels,
        cx: &App,
    ) -> Button {
        let focus = region.focus(id, cx);
        let own = region.control(focus.clone(), room);
        let panel = self.panel.control_within(focus.clone(), room, region);
        gpui_kit::base::ElementExt::on_prepaint(
            button.track_focus(&focus).debug_selector(move || id.into()),
            move |bounds, window, cx| {
                own(vec![bounds], window, cx);
                panel(vec![bounds], window, cx);
            },
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopRow {
    Labelled,
    Icon,
    Bare,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    First,
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageRequest {
    pub generation: u64,
    pub offset: usize,
    pub position: Position,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Revision(usize),
    Page(usize, Position),
}

pub struct Lineage {
    pub repository: PathBuf,
    pub anchor: String,
    pub path: PathBuf,
    pub page: Option<Arc<FileHistoryPage>>,
    pub offset: usize,
    pub selected: Option<usize>,
    pub generation: u64,
    pub pending: Option<PageRequest>,
    pub last_request: Option<PageRequest>,
    pub error_scroll: ScrollHandle,
    pub error: Option<String>,
}

impl Lineage {
    pub fn new(repository: PathBuf, anchor: String, path: PathBuf) -> Self {
        Self {
            repository,
            anchor,
            path,
            page: None,
            offset: 0,
            selected: None,
            generation: 0,
            pending: None,
            last_request: None,
            error_scroll: ScrollHandle::new(),
            error: None,
        }
    }

    pub fn begin(&mut self, offset: usize, position: Position) -> PageRequest {
        self.generation = self.generation.wrapping_add(1);
        let request = PageRequest {
            generation: self.generation,
            offset,
            position,
        };
        self.pending = Some(request);
        self.last_request = Some(request);
        self.error = None;
        request
    }

    pub fn accept(&mut self, request: PageRequest, page: FileHistoryPage) -> bool {
        if self.pending != Some(request) || page.anchor != self.anchor || page.path != self.path {
            return false;
        }
        self.selected = match request.position {
            Position::First => (!page.entries.is_empty()).then_some(0),
            Position::Last => page.entries.len().checked_sub(1),
        };
        self.offset = request.offset;
        self.page = Some(Arc::new(page));
        self.pending = None;
        self.error = None;
        true
    }

    pub fn fail(&mut self, request: PageRequest, message: String) {
        if self.pending == Some(request) {
            self.pending = None;
            self.error = Some(message);
            self.error_scroll = ScrollHandle::new();
        }
    }

    pub fn entry(&self) -> Option<&FileHistoryEntry> {
        self.page.as_ref()?.entries.get(self.selected?)
    }

    pub fn anchor_line(&self) -> String {
        format!("From {} · first-parent lineage", short_oid(&self.anchor))
    }

    pub fn status(&self) -> String {
        let count = self.page.as_ref().map_or(0, |page| page.entries.len());
        if self.pending.is_some() {
            "Reading the requested page…".to_owned()
        } else if count == 0 {
            "No revisions loaded".to_owned()
        } else {
            let more = self.page.as_ref().and_then(|page| page.next_offset);
            format!(
                "Revisions {}–{}{}",
                self.offset + 1,
                self.offset + count,
                if more.is_some() {
                    " · more available"
                } else {
                    " · end of lineage"
                }
            )
        }
    }

    pub fn destination(&self, direction: i32, edge: bool) -> Option<Destination> {
        if self.pending.is_some() {
            return None;
        }
        let page = self.page.as_ref()?;
        if page.entries.is_empty() {
            return None;
        }
        let current = self.selected.unwrap_or(0);
        if edge {
            return Some(Destination::Revision(if direction < 0 {
                0
            } else {
                page.entries.len() - 1
            }));
        }
        if direction < 0 {
            if current > 0 {
                Some(Destination::Revision(current - 1))
            } else {
                (self.offset > 0).then(|| {
                    Destination::Page(self.offset.saturating_sub(PAGE_SIZE), Position::Last)
                })
            }
        } else if current + 1 < page.entries.len() {
            Some(Destination::Revision(current + 1))
        } else {
            page.next_offset
                .map(|offset| Destination::Page(offset, Position::First))
        }
    }
}

pub struct ErrorLines {
    pub error: String,
    pub room: Pixels,
    pub line: LineKey,
    pub scale: f32,
    pub height: Pixels,
}

#[derive(Default)]
pub struct State {
    pub lineage: Option<Lineage>,
    pub task: Option<Task<()>>,
    pub scroll: UniformListScrollHandle,
    pub reveals: Reveals,
    pub regions: std::cell::Cell<Option<Regions>>,
    pub decided: std::cell::RefCell<Option<Decided>>,
    pub error_lines: std::cell::RefCell<Option<ErrorLines>>,
}

impl State {
    pub fn error_lines(&self, error: &str, room: Pixels, window: &Window) -> Pixels {
        let line = LineKey::current(window);
        let scale = window.scale_factor();
        let mut kept = self.error_lines.borrow_mut();
        if let Some(kept) = kept.as_ref().filter(|kept| {
            kept.room == room && kept.line == line && kept.scale == scale && kept.error == error
        }) {
            return kept.height;
        }
        let height = error_text_height(error, room, window);
        *kept = Some(ErrorLines {
            error: error.to_owned(),
            room,
            line,
            scale,
            height,
        });
        height
    }

    pub fn rescale_scroll(&self, ratio: f32) {
        rescale_list_scroll(&self.scroll, ratio);
    }

    pub fn pause_lineage(&mut self) {
        self.task = None;
        if let Some(lineage) = &mut self.lineage {
            lineage.generation = lineage.generation.wrapping_add(1);
            if lineage.pending.take().is_some() {
                lineage.error =
                    Some("History read paused on tab switch; use Retry to continue.".into());
            }
        }
    }

    pub fn forget_failed_page(
        &mut self,
        focus_on_empty: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.reveals.failure.holds_focus(window, cx) {
            window.focus(focus_on_empty, cx);
        }
        self.reveals.failure = FocusReveal::new(Trigger::Keyboard);
    }

    /// Decides `ToolbarSlot` and `Regions` for a frame, reusing the last decision
    /// when `RegionsInputs` match.
    pub fn decide_toolbar(
        &self,
        active: bool,
        frame: PanelFrame,
        whole: ToolbarMetrics,
        whole_icons: Option<ToolbarMetrics>,
        gutter: impl FnOnce() -> ToolbarMetrics,
        window: &Window,
    ) -> ToolbarSlot {
        let PanelFrame {
            width,
            tall,
            pinned,
        } = frame;
        self.regions.set(None);
        let Some(lineage) = self.lineage.as_ref().filter(|_| active) else {
            return ToolbarSlot::Whole;
        };
        let inputs = RegionsInputs::of(lineage, width, tall, pinned, window);
        if let Some(decided) = self
            .decided
            .borrow()
            .as_ref()
            .filter(|decided| decided.inputs == inputs)
        {
            self.regions.set(Some(decided.regions));
            return decided.slot;
        }
        #[cfg(any(test, feature = "test-support"))]
        REGIONS_DECIDED.with(|decided| decided.set(decided.get() + 1));
        let failed = lineage.error.is_some();
        let least = |metrics: ToolbarMetrics| {
            let message = lineage.entry().map(|_| metrics.revision_message_least);
            PanelLeast::of(message, failed, window)
        };
        let labelled_least = least(whole);
        let (slot, metrics, regions) = if labelled_least.total() <= tall {
            let rows = Rows::measure(lineage, whole.room, window);
            let labelled = rows.regions(&labelled_least, tall);
            whole_icons
                .map(|icons| {
                    (
                        ToolbarSlot::WholeIcons,
                        icons,
                        rows.regions(&least(icons), tall),
                    )
                })
                .filter(|(_, _, regions)| regions.hold_more_than(&labelled))
                .unwrap_or((ToolbarSlot::Whole, whole, labelled))
        } else if let Some((icons, icons_least)) = whole_icons
            .map(|icons| (icons, least(icons)))
            .filter(|(_, least)| least.total() <= tall)
        {
            let rows = Rows::measure(lineage, icons.room, window);
            (
                ToolbarSlot::WholeIcons,
                icons,
                rows.regions(&icons_least, tall),
            )
        } else {
            let gutter_metrics = gutter();
            let slot = if lineage.entry().is_some() {
                ToolbarSlot::GutterIcons
            } else {
                ToolbarSlot::Gutter
            };
            let rows = Rows::measure(lineage, gutter_metrics.room, window);
            (
                slot,
                gutter_metrics,
                rows.regions(&least(gutter_metrics), tall),
            )
        };
        self.regions.set(Some(regions));
        self.decided.replace(Some(Decided {
            inputs,
            slot,
            metrics,
            regions,
        }));
        slot
    }

    pub fn render(
        &self,
        view: FileHistoryView<'_>,
        host: Rc<dyn FileHistoryHost>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let Some(lineage) = self.lineage.as_ref() else {
            return div().into_any_element();
        };
        let p = palette(cx);
        let busy = lineage.pending.is_some();
        let newer = lineage.destination(-1, false).is_some();
        let older = lineage.destination(1, false).is_some();
        let count = lineage.page.as_ref().map_or(0, |page| page.entries.len());
        let next_page = lineage.page.as_ref().and_then(|page| page.next_offset);
        let previous_page = lineage.offset.checked_sub(PAGE_SIZE);
        let retry = lineage.last_request;
        let entry = lineage.entry();
        let copy_path = lineage.path.display().to_string();
        let path = copy_path.clone();
        let path_mark = copy_feedback::Mark::new("copy-history-path", &lineage.path);
        let path_copy = path_mark.clone();
        let least = PanelLeast::of(view.message_least, lineage.error.is_some(), window);
        let reveals = &self.reveals;
        let room = appearance::button_ring_room(cx);
        for region in [&reveals.header, &reveals.failure, &reveals.footer] {
            region.reveal(window, cx);
        }
        reveals.panel.reveal(window, cx);
        let cue = ScrollCue::revealing(&reveals.panel, Pixels::ZERO);
        let from = lineage.anchor_line();
        let status = lineage.status();
        let regions = self.regions.get();
        let divider = ScrollCue::divider_height(window);
        let error_scrolls = regions
            .zip(header_room(view.details_room, Pixels::ZERO, window))
            .zip(lineage.error.as_deref())
            .and_then(|((regions, room), error)| {
                let message = match entry {
                    Some(_) => view.message_panel_height?,
                    None => Pixels::ZERO,
                };
                Some(failure_error_scrolls(
                    self.error_lines(error, room, window),
                    &least,
                    regions.body,
                    message,
                    window,
                ))
            });
        let decide = |cue: ScrollCue, scrolls: Option<bool>| match scrolls {
            Some(scrolls) => cue.decided(scrolls),
            None => cue,
        };
        let header_cue = decide(
            ScrollCue::revealing(&reveals.header, room).on(Surface::Panel),
            regions.map(|regions| regions.header_scrolls),
        );
        let footer_cue = decide(
            ScrollCue::revealing(&reveals.footer, room).on(Surface::Panel),
            regions.map(|regions| regions.footer_scrolls),
        );
        let header_gutter = if header_cue.kept() {
            ScrollCue::gutter() + room
        } else {
            Pixels::ZERO
        };
        let footer_gutter = if footer_cue.kept() {
            ScrollCue::gutter() + room
        } else {
            Pixels::ZERO
        };
        let revisions_cue =
            ScrollCue::new(&self.scroll.0.borrow().base_handle, room).on(Surface::Panel);
        let top_row = file_history_top_row(view.details_room, header_gutter, window);
        let page_labels = regions.map_or_else(
            || file_history_page_labels(view.details_room, footer_gutter, window),
            |regions| regions.page_labels,
        );
        let page_button = |id: &'static str, label: &'static str, turn: f32| {
            if page_labels {
                button(id, label, "", false).flex_shrink_0()
            } else {
                compact_control_name(
                    button(id, "", "chevron", false)
                        .icon(
                            Icon::default()
                                .path("icons/chevron.svg")
                                .size(appearance::ui_size(16.))
                                .rotate(gpui_kit::percentage(turn)),
                        )
                        .tooltip(label)
                        .flex_shrink_0(),
                    id,
                    label,
                )
            }
        };
        let from_least = header_room(view.details_room, header_gutter, window).map(|room| {
            let line = laid_out_text_width(
                cached_text_width(&FROM_WIDTH, &from, window, || {
                    line_widths(&[(&from, appearance::ui_text(10.))], window)
                }),
                window,
            );
            (line <= room).then_some(line)
        });

        let back_host = Rc::clone(&host);
        let newer_host = Rc::clone(&host);
        let older_host = Rc::clone(&host);
        let key_host = Rc::clone(&host);
        let retry_host = Rc::clone(&host);
        let copy_list_host = Rc::clone(&host);
        let row_host = Rc::clone(&host);
        let prev_page_host = Rc::clone(&host);
        let next_page_host = Rc::clone(&host);
        let page_for_rows = lineage.page.clone();
        let selected_index = lineage.selected;
        let row_marker = view.row_marker;

        cue.list(
            div()
                .on_children_prepainted(cue.observe(reveals.panel.observe()))
                .id("file-history-panel")
                .debug_selector(|| "file-history-panel".into())
                .overflow_y_scroll()
                .track_scroll(reveals.panel.scroll())
                .size_full()
                .min_w_0()
                .flex()
                .flex_col()
                .bg(rgb(p.panel))
                .border_l_1()
                .border_color(rgb(p.border))
                .child({
                    let header = header_cue
                        .list(
                            div()
                                .on_children_prepainted(header_cue.observe(reveals.header.observe()))
                                .id("file-history-header")
                                .overflow_y_scroll()
                                .track_scroll(reveals.header.scroll())
                                .min_h_0()
                                .px_3()
                                .py_3()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .debug_selector(|| "file-history-top-row".into())
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .when(top_row != TopRow::Bare, |row| {
                                            row.child(
                                                div()
                                                    .debug_selector(|| "file-history-title".into())
                                                    .flex_shrink_0()
                                                    .text_size(appearance::ui_text(12.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(TITLE),
                                            )
                                        })
                                        .when(top_row == TopRow::Bare, |row| row.justify_end())
                                        .child({
                                            let close = if top_row == TopRow::Labelled {
                                                button(
                                                    "close-file-history",
                                                    CLOSE_LABEL,
                                                    "arrow-left",
                                                    false,
                                                )
                                            } else {
                                                button("close-file-history", "", "arrow-left", false)
                                                    .tooltip(CLOSE_TOOLTIP)
                                            };
                                            let close = compact_control_name(
                                                close.flex_shrink_0(),
                                                "close-file-history",
                                                CLOSE_NAME,
                                            )
                                            .on_click(move |_, window, cx| {
                                                back_host.back_to_history(window, cx);
                                            });
                                            reveals.track(
                                                &reveals.header,
                                                "close-file-history",
                                                close,
                                                room,
                                                cx,
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .id("file-history-anchor-path")
                                        .debug_selector(|| "file-history-anchor-path".into())
                                        .flex_shrink_0()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(appearance::ui_text(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(path.clone()).build(window, cx)
                                        })
                                        .child(copy_path.clone()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .debug_selector(|| "file-history-from".into())
                                                .flex_1()
                                                .map(|line| match from_least {
                                                    Some(Some(least)) => line.min_w(least),
                                                    Some(None) => line.min_w(relative(1.)),
                                                    None => line.min_w_0(),
                                                })
                                                .text_size(appearance::ui_text(10.))
                                                .text_color(rgb(p.muted))
                                                .child(from),
                                        )
                                        .child({
                                            let copy = copy_feedback::copy_button(
                                                path_mark,
                                                "",
                                                "Copy file history's anchor path",
                                                cx,
                                            )
                                            .on_click(move |_, window, cx| {
                                                copy_feedback::copy(
                                                    window,
                                                    cx,
                                                    Some(path_copy.clone()),
                                                    "file path",
                                                    copy_path.clone(),
                                                )
                                            });
                                            reveals.track(
                                                &reveals.header,
                                                "copy-history-path",
                                                copy,
                                                room,
                                                cx,
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(appearance::ui_text(10.))
                                        .text_color(rgb(p.muted))
                                        .child(FOLLOWS),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_2()
                                        .child({
                                            let newer =
                                                button("newer-file-revision", "Newer", "", false)
                                                    .disabled(!newer)
                                                    .accessibility_label(
                                                        "Previous newer file revision",
                                                    )
                                                    .on_click(move |_, window, cx| {
                                                        newer_host
                                                            .move_revision(-1, false, window, cx);
                                                    });
                                            reveals.track(
                                                &reveals.header,
                                                "newer-file-revision",
                                                newer,
                                                room,
                                                cx,
                                            )
                                        })
                                        .child({
                                            let older =
                                                button("older-file-revision", "Older", "", false)
                                                    .disabled(!older)
                                                    .accessibility_label("Next older file revision")
                                                    .on_click(move |_, window, cx| {
                                                        older_host
                                                            .move_revision(1, false, window, cx);
                                                    });
                                            reveals.track(
                                                &reveals.header,
                                                "older-file-revision",
                                                older,
                                                room,
                                                cx,
                                            )
                                        })
                                        .child(
                                            div()
                                                .debug_selector(|| {
                                                    "file-history-revision-number".into()
                                                })
                                                .flex_1()
                                                .text_size(appearance::ui_text(10.))
                                                .text_color(rgb(p.muted))
                                                .child(lineage.selected.map_or(
                                                    String::new(),
                                                    |index| {
                                                        format!(
                                                            "Revision {}",
                                                            lineage.offset + index + 1
                                                        )
                                                    },
                                                )),
                                        ),
                                ),
                            "file-history-header-scrollbar",
                        )
                        .debug_selector(|| "file-history-header".into());
                    match regions {
                        Some(regions) => header
                            .h(regions.header - divider)
                            .flex_none()
                            .into_any_element(),
                        None => div()
                            .flex()
                            .flex_col()
                            .max_h(relative(0.30))
                            .flex_shrink(1.)
                            .min_h(least.header)
                            .child(header.flex_shrink(1.).min_h(least.header - divider))
                            .child(ScrollCue::divider(rgb(p.border)))
                            .into_any_element(),
                    }
                })
                .when(regions.is_some(), |panel| {
                    panel.child(ScrollCue::divider(rgb(p.border)))
                })
                .child(
                    div()
                        .flex_1()
                        .min_h(least.body)
                        .flex()
                        .flex_col()
                        .children(
                            view.message_element
                                .map(|message| reveals.panel.region(MESSAGE_REGION, room, message, cx)),
                        )
                        .children(lineage.error.as_ref().map(|error| {
                            let surface = Surface::Removed;
                            let failure_cue =
                                ScrollCue::revealing(&reveals.failure, room).on(surface);
                            let inset = window.pixel_snap(room);
                            let error_cue = decide(
                                ScrollCue::new(&lineage.error_scroll, inset).on(surface),
                                error_scrolls,
                            );
                            let overflows = error_cue.kept();
                            let error_focus = reveals.failure.focus(ERROR_REGION, cx);
                            let tracked = overflows || error_focus.is_focused(window);
                            let keys = lineage.error_scroll.clone();
                            let step = least.error_line;
                            let own = reveals.failure.control(error_focus.clone(), room);
                            let in_panel = reveals.panel.control_within(
                                error_focus.clone(),
                                room,
                                &reveals.failure,
                            );
                            let scroll_host = Rc::clone(&key_host);
                            failure_cue
                                .list(
                                    div()
                                        .on_children_prepainted(
                                            failure_cue.observe(reveals.failure.observe()),
                                        )
                                        .id("file-history-failure")
                                        .debug_selector(|| "file-history-failure".into())
                                        .overflow_y_scroll()
                                        .track_scroll(reveals.failure.scroll())
                                        .min_h_0()
                                        .px_3()
                                        .pt(window.rem_size() * 0.5 - inset)
                                        .pb_2()
                                        .flex()
                                        .flex_col()
                                        .gap_2()
                                        .child(
                                            error_cue
                                                .list(
                                                    div()
                                                        .on_children_prepainted(
                                                            error_cue.observe(|_, _, _| {}),
                                                        )
                                                        .id(ERROR_REGION)
                                                        .debug_selector(|| ERROR_REGION.into())
                                                        .max_h(px(100.) + inset * 2.)
                                                        .min_h_0()
                                                        .overflow_y_scroll()
                                                        .track_scroll(&lineage.error_scroll)
                                                        .when(tracked, |region| {
                                                            region
                                                                .track_focus(
                                                                    &error_focus
                                                                        .clone()
                                                                        .tab_stop(overflows),
                                                                )
                                                                .role(Role::Group)
                                                                .aria_label(ERROR_LABEL)
                                                                .on_key_down(
                                                                    move |event: &KeyDownEvent,
                                                                          _,
                                                                          cx| {
                                                                        let down = match event
                                                                            .keystroke
                                                                            .key
                                                                            .as_str()
                                                                        {
                                                                            "up" => false,
                                                                            "down" => true,
                                                                            _ => return,
                                                                        };
                                                                        let at = -keys.offset().y;
                                                                        let end = keys
                                                                            .max_offset()
                                                                            .y
                                                                            .max(Pixels::ZERO);
                                                                        let to = (if down {
                                                                            at + step
                                                                        } else {
                                                                            at - step
                                                                        })
                                                                        .clamp(Pixels::ZERO, end);
                                                                        if to != at {
                                                                            keys.set_offset(point(
                                                                                keys.offset().x,
                                                                                -to,
                                                                            ));
                                                                            scroll_host.notify(cx);
                                                                        }
                                                                        cx.stop_propagation();
                                                                    },
                                                                )
                                                        })
                                                        .p(inset)
                                                        .text_size(appearance::ui_text(11.))
                                                        .text_color(rgb(p.warning))
                                                        .child(native_accessibility::text(
                                                            ERROR_TEXT,
                                                            error.clone(),
                                                        )),
                                                    "file-history-error-scrollbar",
                                                )
                                                .mx(-inset)
                                                .mb(-inset)
                                                .flex_shrink(1.)
                                                .min_h(least.error_line + inset * 2.)
                                                .children(
                                                    view.focus_ring.edge(&error_focus, rgb(p.accent)),
                                                )
                                                .on_children_prepainted(move |bounds, window, cx| {
                                                    own(bounds.clone(), window, cx);
                                                    in_panel(bounds, window, cx);
                                                }),
                                        )
                                        .child({
                                            let retry_btn =
                                                button(RETRY_PAGE, "Retry page", "refresh", false)
                                                    .disabled(busy || retry.is_none())
                                                    .on_click(move |_, window, cx| {
                                                        if let Some(request) = retry {
                                                            retry_host.load_page(
                                                                request.offset,
                                                                request.position == Position::First,
                                                                window,
                                                                cx,
                                                            );
                                                        }
                                                    });
                                            reveals.track(
                                                &reveals.failure,
                                                RETRY_PAGE,
                                                retry_btn,
                                                room,
                                                cx,
                                            )
                                        }),
                                    "file-history-failure-scrollbar",
                                )
                                .max_h(relative(0.35))
                                .flex_shrink(1.)
                                .min_h(least.failure)
                                .bg(rgb(p.removed_background))
                        }))
                        .child(native_accessibility::clips_children(
                            div()
                                .on_children_prepainted(revisions_cue.observe(
                                    reveals.panel.control(view.file_focus.clone(), room),
                                ))
                                .id("file-revision-list")
                                .debug_selector(|| "file-revision-list".into())
                                .role(Role::ListBox)
                                .aria_label("File revisions, newest first")
                                .tab_stop(true)
                                .key_context("GitTurtleList")
                                .track_focus(&view.file_focus)
                                .on_action(move |_: &InputCopy, window, cx| {
                                    copy_list_host.copy_revision_hash(window, cx);
                                })
                                .flex_1()
                                .relative()
                                .min_h(least.row)
                                .child(if count == 0 {
                                    empty(
                                        if busy {
                                            "Reading file history…"
                                        } else {
                                            "No revisions in this lineage"
                                        },
                                        "History starts at the chosen commit and follows its first parents.",
                                    )
                                } else {
                                    revisions_cue
                                        .around(
                                            uniform_list(
                                                "file-revisions",
                                                count,
                                                move |range: std::ops::Range<usize>, _, cx| {
                                                    let Some(page) = page_for_rows.as_ref() else {
                                                        return Vec::new();
                                                    };
                                                    range
                                                        .map(|index| {
                                                            render_revision_row(
                                                                page,
                                                                index,
                                                                selected_index == Some(index),
                                                                !busy,
                                                                row_marker,
                                                                Rc::clone(&row_host),
                                                                cx,
                                                            )
                                                        })
                                                        .collect::<Vec<_>>()
                                                },
                                            )
                                            .size_full()
                                            .track_scroll(&self.scroll)
                                            .pr(revisions_cue.trailing()),
                                            "file-revisions-scrollbar",
                                        )
                                        .size_full()
                                        .into_any_element()
                                })
                                .children(view.focus_ring.edge(&view.file_focus, rgb(p.accent))),
                        )),
                )
                .when(regions.is_some(), |panel| {
                    panel.child(ScrollCue::divider(rgb(p.border)))
                })
                .child({
                    let footer = footer_cue
                        .list(
                            div()
                                .on_children_prepainted(footer_cue.observe(reveals.footer.observe()))
                                .id("file-history-footer")
                                .overflow_y_scroll()
                                .track_scroll(reveals.footer.scroll())
                                .min_h_0()
                                .p_3()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(appearance::ui_text(10.))
                                        .text_color(rgb(p.muted))
                                        .child(status),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_2()
                                        .child({
                                            let newer =
                                                page_button("newer-file-page", NEWER_PAGE, 0.75)
                                                    .disabled(busy || previous_page.is_none())
                                                    .on_click(move |_, window, cx| {
                                                        if let Some(offset) = previous_page {
                                                            prev_page_host
                                                                .load_page(offset, true, window, cx);
                                                        }
                                                    });
                                            reveals.track(
                                                &reveals.footer,
                                                "newer-file-page",
                                                newer,
                                                room,
                                                cx,
                                            )
                                        })
                                        .child({
                                            let older =
                                                page_button("older-file-page", OLDER_PAGE, 0.25)
                                                    .disabled(busy || next_page.is_none())
                                                    .on_click(move |_, window, cx| {
                                                        if let Some(offset) = next_page {
                                                            next_page_host
                                                                .load_page(offset, true, window, cx);
                                                        }
                                                    });
                                            reveals.track(
                                                &reveals.footer,
                                                "older-file-page",
                                                older,
                                                room,
                                                cx,
                                            )
                                        }),
                                ),
                            "file-history-footer-scrollbar",
                        )
                        .debug_selector(|| "file-history-footer".into());
                    match regions {
                        Some(regions) => footer
                            .h(regions.footer - divider)
                            .flex_none()
                            .into_any_element(),
                        None => div()
                            .flex()
                            .flex_col()
                            .max_h(relative(0.25))
                            .flex_shrink(1.)
                            .min_h(least.footer)
                            .child(ScrollCue::divider(rgb(p.border)))
                            .child(footer.flex_shrink(1.).min_h(least.footer - divider))
                            .into_any_element(),
                    }
                }),
            "file-history-panel-scrollbar",
        )
        .size_full()
        .min_w_0()
        .into_any_element()
    }
}

pub fn header_room(
    details_room: Option<Pixels>,
    gutter: Pixels,
    window: &Window,
) -> Option<Pixels> {
    let room = details_room?;
    Some(if gutter > Pixels::ZERO {
        room + window.rem_size() * 0.75 - gutter
    } else {
        room
    })
}

pub fn file_history_top_row(
    details_room: Option<Pixels>,
    gutter: Pixels,
    window: &Window,
) -> TopRow {
    let Some(room) = header_room(details_room, gutter, window) else {
        return TopRow::Labelled;
    };
    let key = LineKey::current(window);
    let scale = window.scale_factor();
    let drawn = |width: Pixels| px((f32::from(width) * scale).ceil() / scale);
    let title = drawn(cached_width(&TITLE_WIDTH, &key, || {
        shaped_width(
            TITLE,
            appearance::ui_text(12.),
            FontWeight::SEMIBOLD,
            window,
        )
    }));
    let label = cached_width(&CLOSE_LABEL_WIDTH, &key, || {
        line_widths(&[(CLOSE_LABEL, appearance::ui_text(12.))], window)
    });
    let gap = window.rem_size() * 0.5;
    let labelled = drawn(appearance::ui_size(20. + 16. + 6.) + label);
    if title + gap + labelled <= room {
        TopRow::Labelled
    } else if title + gap + drawn(appearance::ui_size(28.)) <= room {
        TopRow::Icon
    } else {
        TopRow::Bare
    }
}

pub fn file_history_page_labels(
    details_room: Option<Pixels>,
    gutter: Pixels,
    window: &Window,
) -> bool {
    header_room(details_room, gutter, window).is_none_or(|room| page_labels_fit(room, window))
}

pub fn revision_metadata_lines(entry: &FileHistoryEntry, full_date: &str) -> [SharedString; 4] {
    let before = entry
        .change
        .old_path
        .as_ref()
        .map_or("Absent".into(), |path| path.display().to_string());
    let after = entry
        .change
        .new_path
        .as_ref()
        .map_or("Absent (deleted)".into(), |path| path.display().to_string());
    [
        format!("{} · {full_date}", summary(&entry.commit.author)).into(),
        format!(
            "{} · {}",
            short_oid(&entry.commit.oid),
            entry.change.status.label()
        )
        .into(),
        entry
            .parent_oid
            .as_ref()
            .map_or(
                "Root revision · compared with an empty tree".into(),
                |parent| format!("Compared with first parent {}", short_oid(parent)),
            )
            .into(),
        if before == after {
            before
        } else {
            format!("Before: {before}\nAfter: {after}")
        }
        .into(),
    ]
}

pub fn render_revision_metadata_fields(fields: [AnyElement; 4], cx: &App) -> AnyElement {
    let p = palette(cx);
    let [author, revision, parent, paths] = fields;
    div()
        .id("file-revision-details")
        .debug_selector(|| "file-revision-details".into())
        .min_w_0()
        .px_3()
        .pt_3()
        .flex()
        .flex_col()
        .gap_2()
        .text_size(appearance::ui_text(11.))
        .text_color(rgb(p.muted))
        .child(author)
        .child(revision)
        .child(parent)
        .child(
            div()
                .debug_selector(|| "file-revision-paths".into())
                .text_color(rgb(p.text))
                .child(paths),
        )
        .into_any_element()
}

fn render_revision_row(
    page: &FileHistoryPage,
    index: usize,
    active: bool,
    enabled: bool,
    row_marker: Rgba,
    host: Rc<dyn FileHistoryHost>,
    cx: &App,
) -> AnyElement {
    let Some(entry) = page.entries.get(index) else {
        return div().into_any_element();
    };
    let p = palette(cx);
    let path = entry.change.path().display().to_string();
    let detail = format!(
        "{} · {} · {}",
        short_oid(&entry.commit.oid),
        entry.change.status.label(),
        summary(&entry.commit.author)
    );
    let subject = summary(&entry.commit.subject);
    let tooltip = format!("{subject}\n{detail}\n{path}");
    div()
        .id(("file-revision", index))
        .debug_selector(move || format!("file-revision-{index}"))
        .role(Role::ListBoxOption)
        .aria_selected(active)
        .when(active, |row| row.aria_active_descendant())
        .aria_label(format!("{subject} · {detail}"))
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        .h(appearance::ui_size(68.))
        .w_full()
        .px_3()
        .py_2()
        .flex()
        .flex_col()
        .justify_center()
        .gap_1()
        .border_l_2()
        .border_color(if active { row_marker } else { rgb(p.panel) })
        .bg(rgb(if active { p.selected } else { p.panel }))
        .hover(|style| style.bg(rgb(p.row_hover(active))))
        .when(enabled, |element| element.cursor_pointer())
        .child(
            div()
                .truncate()
                .text_size(appearance::ui_text(12.))
                .font_weight(FontWeight::MEDIUM)
                .child(subject),
        )
        .child(
            div()
                .truncate()
                .text_size(appearance::ui_text(10.))
                .text_color(rgb(p.muted))
                .child(detail),
        )
        .child(
            div()
                .truncate()
                .text_size(appearance::ui_text(10.))
                .text_color(rgb(p.muted))
                .child(path),
        )
        .on_click(move |_, window, cx| host.select_revision(index, window, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::core::prelude::v1::test;
    use gitturtle_core::{ChangeStatus, Commit, FileChange, FileHistoryEntry, FileHistoryPage};
    use std::path::PathBuf;

    fn change(old: Option<PathBuf>, new: Option<PathBuf>) -> FileChange {
        FileChange {
            old_oid: old.as_ref().map(|_| "a".repeat(40)),
            new_oid: new.as_ref().map(|_| "b".repeat(40)),
            status: if new.is_none() {
                ChangeStatus::Deleted
            } else if old.is_none() {
                ChangeStatus::Added
            } else if old != new {
                ChangeStatus::Renamed
            } else {
                ChangeStatus::Modified
            },
            old_mode: if old.is_some() { "100644" } else { "000000" }.into(),
            new_mode: if new.is_some() { "100644" } else { "000000" }.into(),
            old_path: old,
            new_path: new,
        }
    }

    fn page(lineage: &Lineage, count: usize, next_offset: Option<usize>) -> FileHistoryPage {
        FileHistoryPage {
            anchor: lineage.anchor.clone(),
            path: lineage.path.clone(),
            entries: (0..count)
                .map(|index| FileHistoryEntry {
                    commit: Commit {
                        oid: format!("{index:040x}"),
                        parents: vec!["c".repeat(40)],
                        author: "Author".into(),
                        timestamp: 0,
                        subject: format!("Revision {index}"),
                        body: String::new(),
                    },
                    parent_oid: Some("c".repeat(40)),
                    change: change(Some(lineage.path.clone()), Some(lineage.path.clone())),
                })
                .collect(),
            next_offset,
        }
    }

    fn lineage() -> Lineage {
        Lineage::new("/fixture".into(), "f".repeat(40), "current.txt".into())
    }

    #[test]
    fn superseded_pages_cannot_replace_the_latest_navigation() {
        let mut state = lineage();
        let stale = state.begin(0, Position::First);
        let current = state.begin(PAGE_SIZE, Position::Last);
        assert!(!state.accept(stale, page(&state, PAGE_SIZE, Some(PAGE_SIZE))));
        state.fail(stale, "obsolete failure".into());
        assert_eq!(state.pending, Some(current));
        assert!(state.error.is_none());
        assert!(state.accept(current, page(&state, 3, None)));
        assert_eq!(state.offset, PAGE_SIZE);
        assert_eq!(state.selected, Some(2));
    }

    #[test]
    fn revision_arrows_cross_pages_without_skipping_boundary_entries() {
        let mut state = lineage();
        let request = state.begin(0, Position::Last);
        assert!(state.accept(request, page(&state, PAGE_SIZE, Some(PAGE_SIZE))));
        assert_eq!(
            state.destination(1, false),
            Some(Destination::Page(PAGE_SIZE, Position::First))
        );
        let next = state.begin(PAGE_SIZE, Position::First);
        assert_eq!(state.destination(-1, false), None);
        assert!(state.accept(next, page(&state, 3, None)));
        assert_eq!(state.selected, Some(0));
        assert_eq!(
            state.destination(-1, false),
            Some(Destination::Page(0, Position::Last))
        );
        assert_eq!(state.destination(1, false), Some(Destination::Revision(1)));
        state.selected = Some(2);
        assert_eq!(state.destination(1, false), None);
    }

    #[test]
    fn failed_page_keeps_the_previous_revision_and_retry_offset() {
        let mut state = lineage();
        let first = state.begin(0, Position::Last);
        assert!(state.accept(first, page(&state, PAGE_SIZE, Some(PAGE_SIZE))));
        let selected_oid = state.entry().unwrap().commit.oid.clone();
        let failed = state.begin(PAGE_SIZE, Position::First);
        state.fail(failed, "missing local object".into());
        assert_eq!(state.entry().unwrap().commit.oid, selected_oid);
        assert_eq!(state.offset, 0);
        assert_eq!(state.last_request, Some(failed));
        assert!(state.pending.is_none());
    }

    #[test]
    fn anchor_mismatch_and_empty_pages_do_not_invent_a_revision() {
        let mut state = lineage();
        let request = state.begin(0, Position::First);
        let mut wrong = page(&state, 2, None);
        wrong.anchor = "a".repeat(40);
        assert!(!state.accept(request, wrong));
        assert!(state.page.is_none());
        assert!(state.accept(request, page(&state, 0, None)));
        assert!(state.entry().is_none());
        assert_eq!(state.destination(1, false), None);
        assert_eq!(state.destination(-1, true), None);
    }

    #[test]
    fn revision_selection_preserves_rename_and_absent_deletion_sides() {
        let mut state = lineage();
        let request = state.begin(0, Position::First);
        let mut revisions = page(&state, 2, None);
        let before = PathBuf::from("older/name.txt");
        let after = state.path.clone();
        revisions.entries[0].change = change(Some(after.clone()), None);
        revisions.entries[1].change = change(Some(before.clone()), Some(after.clone()));
        assert!(state.accept(request, revisions));
        let deletion = &state.entry().unwrap().change;
        assert_eq!(deletion.old_path.as_ref(), Some(&after));
        assert!(deletion.new_path.is_none());
        assert!(deletion.new_oid.is_none());
        state.selected = Some(1);
        let rename = &state.entry().unwrap().change;
        assert_eq!(rename.old_path.as_ref(), Some(&before));
        assert_eq!(rename.new_path.as_ref(), Some(&after));
    }

    #[cfg(unix)]
    #[test]
    fn visually_identical_byte_paths_cannot_receive_each_others_pages() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};
        let mut state = lineage();
        state.path = PathBuf::from(OsString::from_vec(b"file-\xff.txt".to_vec()));
        let request = state.begin(0, Position::First);
        let mut wrong = page(&state, 1, None);
        wrong.path = PathBuf::from(OsString::from_vec(b"file-\xfe.txt".to_vec()));
        assert_eq!(state.path.to_string_lossy(), wrong.path.to_string_lossy());
        assert!(!state.accept(request, wrong));
        assert!(state.page.is_none());
    }

    fn grown(rows: &Rows, least: &PanelLeast, talls: impl Iterator<Item = Pixels>) -> Regions {
        let scale = rows.scale;
        let mut last: Option<Regions> = None;
        for tall in talls {
            let at = format!(
                "a {tall:?} panel at scale {scale} with rows {:?} and {:?} over a body \
                 keeping {:?}",
                rows.header, rows.icons, least.body
            );
            let regions = rows.regions(least, tall);
            assert!(
                regions.header + regions.footer + laid_out(least.body, scale) <= tall + SETTLED,
                "{at} keeps the body's least, {regions:?}"
            );
            let footer = match (regions.page_labels, rows.labelled) {
                (true, Some(labelled)) if !regions.footer_scrolls => labelled,
                (true, _) => panic!("{at} labels a footer that does not hold them, {regions:?}"),
                (false, _) => rows.icons,
            };
            for (part, scrolls, held, height) in [
                (
                    "header",
                    regions.header_scrolls,
                    rows.header,
                    regions.header,
                ),
                ("footer", regions.footer_scrolls, footer, regions.footer),
            ] {
                assert!(
                    !scrolls || held - height > AN_END,
                    "{at}: its {part} scrolls past its cue's end, {regions:?}"
                );
            }
            if let Some(last) = last {
                assert!(
                    !(regions.header_scrolls && !last.header_scrolls)
                        && !(regions.footer_scrolls && !last.footer_scrolls),
                    "{at}, grown a device pixel, scrolls a region it held, {last:?} then \
                     {regions:?}"
                );
                assert!(
                    !(last.page_labels && !regions.page_labels),
                    "{at}, grown a device pixel, gives up Newer page's and Older page's \
                     labels, {last:?} then {regions:?}"
                );
            }
            last = Some(regions);
        }
        last.expect("decided regions")
    }

    fn least_over(body: Pixels) -> PanelLeast {
        PanelLeast {
            header: px(40.),
            body,
            failure: Pixels::ZERO,
            error_line: Pixels::ZERO,
            row: px(68.),
            footer: px(30.),
        }
    }

    #[test]
    fn a_footer_the_body_refuses_holds_its_rows_as_the_header_gives_way() {
        let least = least_over(px(240.5));
        let rows = Rows {
            header: px(107.),
            labelled: None,
            icons: px(83.),
            scale: 2.,
        };
        for (tall, header_scrolls) in [(429.5, true), (430., true), (430.5, false)] {
            let regions = rows.regions(&least, px(tall));
            assert!(
                !regions.footer_scrolls && regions.footer == px(83.),
                "a {tall} px panel holds the footer's 83 px of rows, {regions:?}"
            );
            assert_eq!(
                regions.header_scrolls, header_scrolls,
                "a {tall} px panel decides whether the header scrolls, {regions:?}"
            );
        }
        let last = grown(&rows, &least, (850..=870).map(|half| px(half as f32 / 2.)));
        assert!(
            !last.header_scrolls && !last.footer_scrolls,
            "a 435 px panel holds both, {last:?}"
        );
    }

    #[test]
    fn as_a_panel_grows_a_region_once_held_stays_held() {
        for scale in [1., 1.5, 2.] {
            let mut panels: Vec<(f32, f32, Option<f32>, f32)> = Vec::new();
            for header in 0..23 {
                for footer in 0..9 {
                    for labelled in [None, Some(0.), Some(28. + 6.5)] {
                        for body in 0..11 {
                            let icons = 40. + footer as f32 * 6.5;
                            panels.push((
                                60. + header as f32 * 7.25,
                                icons,
                                labelled.map(|taller| icons + taller),
                                150. + body as f32 * 25.3,
                            ));
                        }
                    }
                }
            }
            panels.extend([(97., 40., Some(75.), 150.), (110., 40., Some(74.), 175.3)]);
            for (header, icons, labelled, body) in panels {
                let rows = Rows {
                    header: up(px(header), scale),
                    labelled: labelled.map(|labelled| up(px(labelled), scale)),
                    icons: up(px(icons), scale),
                    scale,
                };
                let least = least_over(px(body));
                let lowest = f32::from(rows.header + rows.icons + least.body);
                let highest =
                    f32::from(rows.header + rows.labelled.unwrap_or(rows.icons) + least.body);
                grown(
                    &rows,
                    &least,
                    (((lowest - 8.) * scale).floor() as i32
                        ..=((highest + 8.) * scale).ceil() as i32)
                        .map(|device| px(device as f32 / scale)),
                );
            }
        }
    }

    #[test]
    fn a_footer_keeps_its_icons_where_its_labels_would_scroll_the_header() {
        for scale in [1., 1.5, 2.] {
            for (header, icons, labelled, body, from, to) in [
                (100., 60., 94., 200., 386., 400.),
                (60., 40., 75., 175.3, 302., 316.),
            ] {
                let rows = Rows {
                    header: up(px(header), scale),
                    labelled: Some(up(px(labelled), scale)),
                    icons: up(px(icons), scale),
                    scale,
                };
                let least = least_over(px(body));
                let devices = (from * scale) as i32..=(to * scale) as i32;
                for tall in devices.clone().map(|device| px(device as f32 / scale)) {
                    let regions = rows.regions(&least, tall);
                    assert!(
                        !regions.header_scrolls && !regions.footer_scrolls,
                        "a {tall:?} panel at scale {scale} with header rows {header} px over \
                         footers of {icons} and {labelled} px holds both, {regions:?}"
                    );
                }
                let last = grown(
                    &rows,
                    &least,
                    devices.map(|device| px(device as f32 / scale)),
                );
                assert!(
                    last.page_labels,
                    "a {to} px panel at scale {scale} with header rows {header} px labels \
                     Newer page and Older page, {last:?}"
                );
            }
        }
    }
}
