use super::*;
use crate::native_accessibility::LiveRegion as _;
use gpui_kit::prelude::FluentBuilder;
use std::cell::RefCell;

/// Empties [`STATUS_TEXT`], for a test that counts what it measures: a GPUI
/// test's seeds share the thread and its cache, so from the second seed on
/// every line it draws was kept by the first.
#[cfg(test)]
pub(crate) fn forget_status_text() {
    STATUS_TEXT.with_borrow_mut(|cache| *cache = Measured::new());
}

/// Back's tooltip on the Settings page, which reads `label` (back to
/// Projects or to the repository, as Settings was opened) and Back's
/// shortcut, formatted only when the label changes: every frame of Settings
/// formatted it again.
pub(super) fn settings_back_tooltip(label: &'static str) -> SharedString {
    SETTINGS_BACK_TOOLTIP.with_borrow_mut(|kept| {
        if let Some((kept_label, tooltip)) = kept.as_ref()
            && *kept_label == label
        {
            return tooltip.clone();
        }
        #[cfg(test)]
        SETTINGS_BACK_TOOLTIP_FORMATTED.with(|formatted| formatted.set(formatted.get() + 1));
        let tooltip = SharedString::from(format!("{label} · {}[", primary_label()));
        *kept = Some((label, tooltip.clone()));
        tooltip
    })
}

/// Empties [`STATUS_WIDTHS`] and [`SETTINGS_BACK_TOOLTIP`], for a test that
/// counts what the status bar's hints and Settings' Back build: a GPUI
/// test's seeds share the thread and its caches.
#[cfg(test)]
pub(crate) fn forget_status_hints() {
    STATUS_WIDTHS.with_borrow_mut(|cache| *cache = Measured::new());
    SETTINGS_BACK_TOOLTIP.set(None);
}

/// The status bar's warning while a local watch needs Refresh, and its two
/// actions. They stay whole: the hints give way beside them.
pub(super) const WATCH_WARNING: &str = "Some changes need Refresh";
pub(super) const WATCH_REFRESH: &str = "Refresh";
pub(super) const WATCH_DETAILS: &str = "Details…";
/// The height of the warning's controls in the 26 px bar, and the side of
/// Details… where it is drawn as its icon, at the default interface size
/// ([`watch_control_height`]).
pub(super) const WATCH_CONTROL: f32 = 20.;

/// The height of the warning's Refresh and Details… in the 26 px status
/// bar: [`WATCH_CONTROL`], or less where the Button focus ring outside them
/// would not fit inside the bar below its 1 px top rule. At 13 pt the bar
/// holds 25 px there, and the ring of a 20 px control ran 0.5 px past the
/// window's foot, cut along its bottom.
pub(super) fn watch_control_height(cx: &App) -> Pixels {
    let room = appearance::ui_size(26.) - px(1.) - appearance::button_ring_room(cx) * 2.;
    appearance::ui_size(WATCH_CONTROL).min(room)
}

/// What the status bar's keyboard hints follow from
/// (`GitTurtle::key_hints`): under a modal dialog or sheet, the keys of the
/// dialog control holding focus; else the page, and on a Repository page its
/// mode, or Working's diff text holding focus with its per-line checkboxes
/// shown, where Space selects lines, for unstaging where `PartialLines` is
/// true (`diff_view::DiffView::line_keys`). The bar's measured hints are
/// kept by it with the font, sizes and scale factor ([`STATUS_WIDTHS`]), so
/// a frame builds the hints, their forms and their widths only where one of
/// those changes: every frame built the page's hints again, a few
/// allocations each, to look the widths up by them.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum HintsFor {
    Dialog(shortcuts::DialogKeys),
    Settings,
    Projects,
    Repository(WorkspaceMode),
    PartialLines(bool),
}

impl HintsFor {
    /// The hints, each key with what it does.
    pub(crate) fn hints(self) -> shortcuts::KeyHints {
        #[cfg(test)]
        KEY_HINTS_BUILT.with(|built| built.set(built.get() + 1));
        let key = |key: &str, action| (key.to_owned(), action);
        let escape = |action| key(shortcuts::ESCAPE, action);
        shortcuts::KeyHints::new(match self {
            Self::Dialog(keys) => return keys.key_hints(),
            Self::Settings => vec![key("Tab", "Move between controls"), escape("Back")],
            Self::Projects => vec![
                (format!("{}O", primary_label()), "Open repository"),
                escape("Back"),
            ],
            Self::Repository(WorkspaceMode::Compare) => {
                vec![escape("Back to history"), key("↑↓", "Files")]
            }
            Self::Repository(WorkspaceMode::Working) => {
                vec![key("↑↓", "Review files"), escape("Back to history")]
            }
            Self::PartialLines(unstage) => vec![
                (
                    shortcuts::key_label("space"),
                    if unstage {
                        "Select lines to unstage"
                    } else {
                        "Select lines to stage"
                    },
                ),
                escape("Back to history"),
            ],
            Self::Repository(WorkspaceMode::History) => vec![
                (format!("{}F", primary_label()), "Search"),
                key("↑↓", "Navigate"),
                key(shortcuts::ENTER, "Open file"),
            ],
        })
    }
}

/// What [`STATUS_WIDTHS`] keeps each [`StatusWidths`] by: the line key, the
/// window's scale factor and what the hints follow from.
pub(super) type StatusWidthsKey = (LineKey, u32, Option<HintsFor>);

/// What the status bar's fitting measures, in the font and sizes of a
/// [`LineKey`]: each form its keyboard hints can take, in the order they
/// give way (`shortcuts::KeyHints::giving_way`: whole, their keys alone,
/// then fewer keys, Escape the last to go); the
/// warning's words, Refresh and Details…, labelled or as its icon, with the
/// gaps between; and the ellipsis the status line keeps at least.
pub(super) struct StatusWidths {
    pub(super) forms: Vec<(SharedString, Pixels)>,
    /// The whole form with the spare hints after the others, where there
    /// are any (`shortcuts::KeyHints::spare`).
    pub(super) spare: Option<(SharedString, Pixels)>,
    pub(super) warning: Pixels,
    pub(super) warning_compact: Pixels,
    pub(super) ellipsis: Pixels,
}

/// How the status bar lays out in a window (`GitTurtle::fit_status_bar`):
/// the form of the keyboard hints it has room for, if any, whether the
/// watch warning's Details… is drawn as its icon, and where the status
/// line's text ends where it keeps only some of its parts
/// ([`status_parts_end`]).
#[derive(Debug, PartialEq, Eq)]
pub(super) struct StatusFit {
    pub(super) hints: Option<SharedString>,
    pub(super) details_icon: bool,
    pub(super) parts: Option<usize>,
}

/// Widths of status line texts, by text, line key and scale factor
/// ([`status_line_width`]).
pub(super) type StatusLineWidths = RefCell<Measured<(LineKey, u32, String), Pixels>>;

/// The laid-out widths of status line texts' leading whole parts, each with
/// the byte where it ends, and last their whole widths, by text, line key and
/// scale factor ([`status_part_widths`]).
pub(super) type StatusPartWidths = RefCell<Measured<(LineKey, u32, String), Vec<(usize, Pixels)>>>;

/// The width of `text` in the status line, kept in `cache` for each text,
/// font, size and scale factor drawn lately, so windows drawn in turn keep
/// their own; `measure` lays it out where it is not kept. Finding a kept
/// text allocates nothing.
fn status_line_width(
    cache: &'static std::thread::LocalKey<StatusLineWidths>,
    text: &str,
    window: &Window,
    measure: impl FnOnce() -> Pixels,
) -> Pixels {
    let (line, scale) = (LineKey::current(window), window.scale_factor().to_bits());
    cache.with_borrow_mut(|cache| {
        *cache.get_where(
            |(kept, kept_scale, kept_text)| {
                *kept == line && *kept_scale == scale && kept_text == text
            },
            || (line.clone(), scale, text.to_owned()),
            |_| measure(),
        )
    })
}

/// The status line's whole `text` as it is laid out: for a text with parts
/// ([`STATUS_SEPARATOR`]), the last of the widths its parts are read from
/// ([`STATUS_PARTS`]), which the line's fitting lays it out for anyway;
/// for another, its own layout ([`STATUS_TEXT`]). Each laid out a text with
/// parts once more where spare hints asked for its whole width. Both are
/// rounded once, the one way layout rounds a text element
/// ([`laid_out_text_width`]): a text without parts was rounded to a whole
/// pixel only, at scale 1.5 up to a device pixel short of the same words
/// with a part after them, so the line could fit a text in one place and
/// not in another.
pub(super) fn whole_status_width(text: &str, window: &Window) -> Pixels {
    if text.contains(STATUS_SEPARATOR) {
        return status_parts(text, window, |widths| {
            widths.last().map_or(px(0.), |(_, width)| *width)
        });
    }
    status_line_width(&STATUS_TEXT, text, window, || {
        #[cfg(test)]
        STATUS_TEXT_MEASURED.with(|measured| measured.set(measured.get() + 1));
        let weight = window.text_style().font_weight;
        laid_out_text_width(
            shaped_width(text, appearance::ui_text(10.), weight, window),
            window,
        )
    })
}

/// What separates the parts of a status line, such as "1 changed file",
/// "content read 12.3 ms" and "captured snapshot".
pub(super) const STATUS_SEPARATOR: &str = " · ";

/// A status line's text joined from its parts where one comes from user
/// text, such as a path, which can hold [`STATUS_SEPARATOR`] itself: the
/// line gives way only where its parts end ([`status_parts_end`]), never
/// inside one. Split at every separator it holds, a cloned repository's
/// "Repository cloned · demo · /srv/clones/a · b · open its repository tab
/// or folder" gave way inside the path and read "Repository cloned · demo ·
/// /srv/clones/a", a whole path, and another one.
#[derive(Default)]
pub(crate) struct StatusParts {
    text: String,
    /// The byte where each part but the last ends.
    ends: Vec<usize>,
}

impl StatusParts {
    pub(crate) fn join(parts: &[&str]) -> Self {
        let mut joined = Self::default();
        for (index, part) in parts.iter().enumerate() {
            if index > 0 {
                joined.ends.push(joined.text.len());
                joined.text.push_str(STATUS_SEPARATOR);
            }
            joined.text.push_str(part);
        }
        joined
    }

    /// Where `text`'s parts end, where it is this text; another, as the
    /// status line says once anything else has replaced it, gives way at
    /// each separator it holds.
    pub(super) fn ends_in(&self, text: &str) -> Option<&[usize]> {
        (self.text == text).then_some(self.ends.as_slice())
    }
}

/// The one line of a status text the bar draws before its parts give way
/// ([`first_status_line`]).
#[derive(Clone, Copy)]
pub(super) struct StatusLine<'a> {
    /// The line, a slice of the status text.
    text: &'a str,
    /// Where it starts in the status text, after the line breaks it begins
    /// with.
    start: usize,
    /// Where the status text's parts end, where a part comes from user text
    /// ([`StatusParts`]).
    ends: Option<&'a [usize]>,
    /// Whether a line break inside its part ends it, so it is drawn ending
    /// in an ellipsis.
    ellipsis: bool,
    /// Whether it is the whole status text, but for the line breaks it ends
    /// in.
    whole: bool,
}

impl StatusLine<'_> {
    /// Whether a part of the line ends at its byte `end`, where a separator
    /// starts: at one of its known `ends`, else at every separator.
    pub(super) fn part_ends_at(&self, end: usize) -> bool {
        self.ends
            .is_none_or(|ends| ends.contains(&(self.start + end)))
    }

    /// The room the ellipsis it ends in takes beside its text, `ellipsis`
    /// wide, or none.
    pub(super) fn ellipsis_room(&self, ellipsis: Pixels) -> Pixels {
        if self.ellipsis { ellipsis } else { px(0.) }
    }
}

/// The line of the status line's `text` that the bar draws before its parts
/// give way ([`status_parts_end`]): the bar is one line high and never draws
/// a second. Drawn whole, a read's error that names its folder on a line
/// after its reason, as a marked tab's does (`repository_access::explain`),
/// laid out as two lines centred in the 26 px bar, the first above the
/// bar's top edge, where the page painted over it. Line breaks the text
/// ends in are trimmed, so "Up to date" and a line break is drawn whole,
/// and those it begins with are skipped, so its first line with text is
/// drawn. A line break inside the first part ends the line there, in an
/// ellipsis, so a path cut at its break never reads as another, whole path;
/// where `ends` knows the text's parts ([`StatusParts`]), one inside a
/// later part ends the line with the part before it, as that part would
/// give way. A text whose parts are not known takes the break as falling
/// in its first part, since a separator in it can lie inside user data. A
/// line that is not the whole text is shortened, as one that drops a part
/// is: its tooltip and accessible value keep the whole text
/// (`GitTurtle::render_status_line`).
fn first_status_line<'a>(text: &'a str, ends: Option<&'a [usize]>) -> StatusLine<'a> {
    let trimmed = text.trim_end_matches(['\n', '\r']);
    let rest = trimmed.trim_start_matches(['\n', '\r']);
    let start = trimmed.len() - rest.len();
    let line = |text, ellipsis, whole| StatusLine {
        text,
        start,
        ends,
        ellipsis,
        whole,
    };
    let Some(newline) = rest.find('\n') else {
        return line(rest, false, start == 0);
    };
    let head = line(&rest[..newline], false, false);
    // Only a part whose end is known gives way at a break: a separator in a
    // text without known ends can lie inside user data, as in a read's
    // error naming a repository at "/srv/a · b", whose break would end the
    // line at "/srv/a", a whole-looking path, at any width.
    let part_before = ends.and_then(|ends| {
        head.text
            .match_indices(STATUS_SEPARATOR)
            .map(|(end, _)| end)
            .filter(|end| ends.contains(&(start + end)))
            .last()
    });
    match part_before {
        Some(end) => line(&head.text[..end], false, false),
        None => line(
            head.text.strip_suffix('\r').unwrap_or(head.text),
            true,
            false,
        ),
    }
}

/// How the latest frame that drew the status line laid it out
/// (`GitTurtle::render_status_line`): the text it says, the width and text
/// size it laid that text out at, whether it drops a part or a line of it,
/// and so whether the line is shortened, decided as that frame prepainted the
/// line, in the line's own text style, as a dialog's error line decides
/// (`tags::error_line`). Kept together, so a hover never pairs one frame's
/// text with another's width, and decided again only when one of them
/// changes, so a steady frame measures nothing; the text's width itself is
/// kept for each text drawn lately (`whole_status_width`).
struct StatusLaidOut {
    text: SharedString,
    width: Pixels,
    size: Pixels,
    dropped: bool,
    cut: bool,
}

impl StatusLaidOut {
    /// Whether this is `text` laid out `width` wide at `size`, a part of it
    /// dropped where `dropped`.
    pub(super) fn is(&self, text: &str, width: Pixels, size: Pixels, dropped: bool) -> bool {
        self.width == width
            && self.size == size
            && self.dropped == dropped
            && self.text.as_ref() == text
    }
}

/// The texts the status line built for a status and its fit
/// (`GitTurtle::render_status_line`): its whole text as its accessible value
/// carries it, bounded (`native_accessibility::bounded_accessible_text`),
/// and the text it draws ([`GitTurtle::status_line_drawn_text`]), the same
/// shared text where it draws the whole. Kept for the window's status line
/// and built again only when the status or its fit changes, decided without
/// building them (`native_accessibility::carries_accessible_text`), as a
/// dialog's error line keeps its text (`tags::error_line`): a status that
/// stays, as a marked tab's reason does, copies nothing in a steady frame.
struct KeptStatusText {
    whole: SharedString,
    parts: Option<usize>,
    drawn: SharedString,
}

impl KeptStatusText {
    /// Whether these are the texts for the status `text` drawn to `parts`.
    pub(super) fn is(&self, text: &str, parts: Option<usize>) -> bool {
        self.parts == parts && native_accessibility::carries_accessible_text(&self.whole, text)
    }
}

/// Where the status `line` ends in a box `room` wide: all of it where it
/// fits (`None`), else after the last of its whole parts
/// ([`STATUS_SEPARATOR`]) that fit with those before it, else after its
/// first, which ends in an ellipsis. A part so reads whole or gives way
/// whole with the parts after it: at 18 pt in a 461 px half tile, Compare's
/// whole keyboard hints left "1 changed file · content read 12.3 ms" too
/// little room, and the app drew its timing cut mid-number. Its parts end
/// at each separator, or only at its known ends where a part comes from
/// user text ([`StatusLine::part_ends_at`]). Where a line break ends the
/// line, its ellipsis, `ellipsis` wide, keeps its room after whatever is
/// drawn, as the bar's fitting keeps it, so the line gives way before it
/// would run into the toolkit's own truncation. The widths are kept for
/// each text, from one layout of it ([`status_part_widths`]).
fn status_parts_end(
    line: StatusLine,
    room: Pixels,
    ellipsis: Pixels,
    window: &Window,
) -> Option<usize> {
    let text = line.text;
    if !text.contains(STATUS_SEPARATOR) {
        return None;
    }
    let room = room - line.ellipsis_room(ellipsis);
    status_parts(text, window, |widths| {
        let (whole, leading) = widths.split_last()?;
        if whole.1 <= room {
            return None;
        }
        let leading = leading.iter().filter(|(end, _)| line.part_ends_at(*end));
        let first = leading.clone().next();
        Some(
            leading
                .rev()
                .find(|(_, width)| *width <= room)
                .or(first)
                .map_or(whole.0, |(end, _)| *end),
        )
    })
}

/// `read` of the laid-out widths of `text`'s parts ([`status_part_widths`]),
/// kept for each text, font, size and scale factor drawn lately
/// ([`STATUS_PARTS`]).
fn status_parts<T>(text: &str, window: &Window, read: impl FnOnce(&[(usize, Pixels)]) -> T) -> T {
    let (line, scale) = (LineKey::current(window), window.scale_factor().to_bits());
    STATUS_PARTS.with_borrow_mut(|cache| {
        read(cache.get_where(
            |(kept, kept_scale, kept_text)| {
                *kept == line && *kept_scale == scale && kept_text == text
            },
            || (line.clone(), scale, text.to_owned()),
            |_| status_part_widths(text, window),
        ))
    })
}

/// The laid-out widths of `text`'s leading whole parts, each with the byte
/// where it ends, and last its whole width, all read from one layout of the
/// line: a new status line costs one layout, however many parts it has.
fn status_part_widths(text: &str, window: &Window) -> Vec<(usize, Pixels)> {
    #[cfg(test)]
    LINE_LAYOUTS.with(|count| count.set(count.get() + 1));
    let style = window.text_style();
    let layout = window.text_system().layout_line(
        text,
        appearance::ui_text(10.),
        &[style.to_run(text.len())],
        None,
    );
    text.match_indices(STATUS_SEPARATOR)
        .map(|(end, _)| end)
        .chain([text.len()])
        .map(|end| (end, laid_out_text_width(layout.x_for_index(end), window)))
        .collect()
}

/// A failure the operation error banner shows: the whole report, which
/// Details… and the alert keep, with the one line of it the banner draws,
/// built once where the failure arrives so a frame scans nothing, however
/// long Git's output makes the report. It reads as its report wherever only
/// the text matters (`Deref`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OperationFailure {
    report: String,
    banner: SharedString,
    /// The line is drawn whole, wrapped to as many lines as it needs as the
    /// notice's is: a write core refused before it started Git
    /// ([`Self::of`]). Every other line is cut to one with an ellipsis.
    whole: bool,
}

impl OperationFailure {
    /// `error` as the banner shows it: the summary core typed onto it where
    /// it still had Git's streams apart, otherwise the report's first line
    /// with text ([`From<String>`]). Never read back from the report's text:
    /// core's words open a report's first line, so no line of Git's first
    /// output ever starts one, and a banner that searched the report for a
    /// marker lost what `git fetch nope` says went wrong.
    ///
    /// A write core refused before it started Git is core's own sentence,
    /// naming the repository's path and the one Git's discovery finds there,
    /// and its line is drawn whole (`gitturtle_core::write_refused`),
    /// wrapped on screen: cut at 220 characters, the refusal of a
    /// repository in macOS's temporary folder lost "Git was not started"
    /// and the path Git now finds, and cut to one line on screen it lost
    /// them in any window narrower than about 1,600 pixels.
    pub(crate) fn of(error: &anyhow::Error) -> Self {
        let report = gitturtle_core::strip_bidi_controls(&format!("{error:#}")).into_owned();
        if gitturtle_core::write_refused(error) {
            let banner = first_line_with_text(&report).to_owned().into();
            return Self {
                report,
                banner,
                whole: true,
            };
        }
        Self::summarized(report, gitturtle_core::failure_summary(error))
    }

    /// This failure with `sentence`, what the window does about it, after
    /// its report and its line alike.
    pub(crate) fn followed_by(self, sentence: &str) -> Self {
        let sentence = gitturtle_core::strip_bidi_controls(sentence);
        Self {
            report: format!("{} {sentence}", self.report),
            banner: format!("{} {sentence}", self.banner).into(),
            whole: self.whole,
        }
    }

    /// `error`, a read's failure named by `what`: "`what`: …", in its report
    /// and its line alike, redacted and stripped of Unicode bidi overrides so
    /// echoed Git config values cannot leak through `Details…` or banners.
    pub(crate) fn of_read(what: &str, error: &anyhow::Error) -> Self {
        let report = gitturtle_core::redact_diagnostic(&format!("{what}: {error:#}"));
        let summary = gitturtle_core::failure_summary(error)
            .map(|line| gitturtle_core::redact_diagnostic(&format!("{what}: {line}")));
        Self::summarized(report, summary)
    }

    /// `report`, whose banner line is `summary` where it has one, otherwise
    /// its first line with text.
    pub(crate) fn summarized(report: String, summary: Option<String>) -> Self {
        let report = gitturtle_core::strip_bidi_controls(&report).into_owned();
        let summary = summary.map(|line| gitturtle_core::strip_bidi_controls(&line).into_owned());
        let banner = banner_line(summary.as_deref().unwrap_or(&report));
        Self {
            report,
            banner,
            whole: false,
        }
    }

    /// The line the banner draws.
    pub(crate) fn banner(&self) -> SharedString {
        self.banner.clone()
    }
}

/// At most 220 characters of `text`'s first line with text; `text` as it
/// stands when no line of it has any.
fn banner_line(text: &str) -> SharedString {
    first_line_with_text(text)
        .chars()
        .take(220)
        .collect::<String>()
        .into()
}

/// `text`'s first line with text; `text` as it stands when no line of it
/// has any.
fn first_line_with_text(text: &str) -> &str {
    text.lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or(text)
}

impl From<String> for OperationFailure {
    /// A failure carrying no typed summary: its banner line is the report's
    /// first line with text.
    fn from(report: String) -> Self {
        Self::summarized(report, None)
    }
}

impl From<&str> for OperationFailure {
    fn from(report: &str) -> Self {
        report.to_owned().into()
    }
}

impl std::ops::Deref for OperationFailure {
    type Target = str;

    fn deref(&self) -> &str {
        &self.report
    }
}

impl std::fmt::Display for OperationFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.report)
    }
}

#[cfg(test)]
thread_local! {
    /// The line the operation error banner drew last.
    pub(super) static BANNER_DRAWN: RefCell<Option<SharedString>> = const { RefCell::new(None) };
    /// The focus of the refusal's box the banner drew last
    /// ([`RefusalBox`]), held weakly.
    static REFUSAL_FOCUS: RefCell<Option<WeakFocusHandle>> = const { RefCell::new(None) };
}

#[cfg(test)]
impl GitTurtle {
    /// The operation error's whole report.
    pub(crate) fn operation_error_text(&self) -> Option<String> {
        self.operation_error.as_deref().map(str::to_owned)
    }
}

#[cfg(test)]
impl OperationFailure {
    /// A refusal before Git started whose report and line are `sentence`,
    /// drawn whole as core's refusal is ([`Self::of`]), for a refusal
    /// shorter than core's words.
    pub(crate) fn refused(sentence: &str) -> Self {
        Self {
            report: sentence.to_owned(),
            banner: sentence.to_owned().into(),
            whole: true,
        }
    }
}

/// Whether the refusal's box the banner drew last holds focus.
#[cfg(test)]
pub(crate) fn refusal_box_focused(window: &Window) -> bool {
    REFUSAL_FOCUS.with_borrow(|focus| {
        focus
            .as_ref()
            .and_then(WeakFocusHandle::upgrade)
            .is_some_and(|focus| focus.is_focused(window))
    })
}

/// The box a refusal before Git started is drawn in, in the operation error
/// banner, kept from frame to frame while the window draws, whether a
/// refusal shows it or not ([`RefusalBox::kept`]): its focus, a Tab stop
/// only while its words overflow it, the scroll of the refusal it was last
/// drawn with, so another refusal, or the same one again, opens at its top,
/// and the control the shown refusal's write was refused on, which focus the
/// box holds as it goes is given back to
/// ([`GitTurtle::return_refusal_focus`]).
pub(super) struct RefusalBox {
    pub(super) focus: FocusHandle,
    pub(super) scroll: RefCell<Option<(Refusal, ScrollHandle)>>,
    /// The refusal shown and where focus rested as it was first drawn, the
    /// control the person pressed, held weakly so a control its frame no
    /// longer draws is let go; `None` while no refusal shows the box.
    pub(super) refused_on: RefCell<Option<(Refusal, Option<WeakFocusHandle>)>>,
}

/// Which refusal a [`RefusalBox`] shows: the window's count of refusals
/// (`GitTurtle::error_refusals`), which the same refusal asked again moves,
/// and its line, which a refusal from another flow or another tab changes
/// without moving the count. Keyed on the line alone, the same refusal
/// again opened where the last was left scrolled.
type Refusal = (usize, SharedString);

impl RefusalBox {
    /// The window's box. Kept only while a frame drew it, the box went with
    /// a refusal a line Git answered replaced while it held focus, and focus
    /// stayed on its handle, which the window's ring kept alive with no
    /// frame drawing it: no key context reached a binding, so Tab moved
    /// nothing, and the next refusal's box, under another handle, was never
    /// reached.
    pub(super) fn kept(window: &mut Window, cx: &mut App) -> std::rc::Rc<Self> {
        window
            .use_keyed_state(ElementId::from("operation-error-box"), cx, |_, cx| {
                std::rc::Rc::new(RefusalBox {
                    focus: cx.focus_handle(),
                    scroll: RefCell::default(),
                    refused_on: RefCell::default(),
                })
            })
            .read(cx)
            .clone()
    }

    /// Scrolls `scroll` one line of `line`, `down` or up, to the next whole
    /// line's edge, as far as its ends, so a box that holds whole lines
    /// holds them still, whatever a wheel left it at. Returns whether it
    /// moved.
    pub(super) fn scroll_a_line(scroll: &ScrollHandle, line: Pixels, down: bool) -> bool {
        let (at, end) = (-scroll.offset().y, scroll.max_offset().y.max(Pixels::ZERO));
        // Within a hundredth of a line of an edge is at it: GPUI rounds the
        // offsets it keeps.
        let lines = at / line;
        let to = if down {
            (lines + 0.01).floor() + 1.
        } else {
            (lines - 0.01).ceil() - 1.
        };
        let to = (line * to).clamp(Pixels::ZERO, end);
        if to == at {
            return false;
        }
        scroll.set_offset(point(scroll.offset().x, -to));
        true
    }
}

impl GitTurtle {
    /// The operation error banner's line for `error`. A refusal before Git
    /// started ([`OperationFailure::of`]) wraps to as many lines as it needs,
    /// as the notice does, so the path Git now finds and "Git was not
    /// started" are read at every width, in a box at most a scaled 100 px
    /// tall that holds whole lines, so none is cut by its clip. Where its
    /// words are taller, as at 18 pt in a 461 × 490 half tile, the box
    /// scrolls, cued by the toolkit's scrollbar as every scrolling region is
    /// (`tags::ScrollCue`), and is a Tab stop that Up and Down scroll a line
    /// at a time, ringed on its own edge, which assistive technology reads
    /// by the alert's whole report, its ring 3 px out from the words on
    /// every side; where they fit it draws no scrollbar and is
    /// no stop, as the rewritten series' failed preview draws none and is
    /// none either (`rewrite_review::SeriesBrowser::failure_box`). Made to
    /// fit while it holds focus, it keeps focus and its ring until the next
    /// Tab; gone while it holds focus, it gives focus to the control the
    /// write was refused on ([`Self::return_refusal_focus`]). It once
    /// scrolled with nothing to say so and no key to reach its
    /// last sentence. A line Git answered stays one line, cut with an
    /// ellipsis.
    pub(super) fn operation_error_line(
        &self,
        error: &OperationFailure,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(test)]
        BANNER_DRAWN.with_borrow_mut(|drawn| *drawn = Some(error.banner()));
        let size = crate::appearance::ui_text(11.);
        let summary = |summary: Div| {
            summary
                // A fresh node for each refusal, so the same one again is
                // announced again.
                .id(("operation-error-summary", self.error_refusals))
                .debug_selector(|| "operation-error-summary".into())
                // The whole report, which Git's output can make megabytes
                // long, bounded as every long accessible text is, and said
                // once: a multi-megabyte name and value went to assistive
                // technology in every frame.
                .alert(native_accessibility::bounded_accessible_text(&**error))
                .text_size(size)
        };
        if !error.whole {
            return native_accessibility::recorded(
                summary(div())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(error.banner()),
            )
            .into_any_element();
        }
        let refusal: Refusal = (self.error_refusals, error.banner());
        let kept = RefusalBox::kept(window, cx);
        let scroll = {
            let mut shown = kept.scroll.borrow_mut();
            match &*shown {
                Some((drawn, scroll)) if *drawn == refusal => scroll.clone(),
                _ => {
                    let scroll = ScrollHandle::new();
                    *shown = Some((refusal, scroll.clone()));
                    scroll
                }
            }
        };
        let focus = &kept.focus;
        #[cfg(test)]
        REFUSAL_FOCUS.with_borrow_mut(|kept| *kept = Some(focus.downgrade()));
        // The most whole lines a scaled 100 px holds, as the line's text
        // lays them out: the bound itself cut a line at either edge.
        let line = crate::image_compare::text_line(size, window);
        let most = line * (crate::appearance::ui_size(100.) / line).floor().max(1.);
        let cue =
            crate::tags::ScrollCue::new(&scroll, Pixels::ZERO).on(crate::tags::Surface::Removed);
        let overflows = cue.kept();
        let tracked = overflows || focus.is_focused(window);
        let keys = scroll.clone();
        let ring = self.focus_ring.edge(focus, rgb(palette(cx).accent));
        let summary = cue.list(
            summary(div().on_children_prepainted(cue.observe(|_, _, _| {})))
                .max_h(most)
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .when(tracked, |summary| {
                    summary
                        // The handle carries the Tab stop: GPUI ignores
                        // the `tab_stop` of the div that tracks it.
                        .track_focus(&focus.clone().tab_stop(overflows))
                        .on_key_down(cx.listener(move |_, event: &KeyDownEvent, _, cx| {
                            let modifiers = &event.keystroke.modifiers;
                            if modifiers.modified() {
                                return;
                            }
                            let down = match event.keystroke.key.as_str() {
                                "up" => false,
                                "down" => true,
                                _ => return,
                            };
                            if RefusalBox::scroll_a_line(&keys, line, down) {
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }))
                })
                .child(
                    div()
                        .debug_selector(|| "operation-error-text".into())
                        .child(error.banner()),
                ),
            "operation-error-scrollbar",
        );
        // Its keyboard ring on the box's own edge, which keeps its room
        // around the scrolling words and pulls it back out of the banner's
        // padding, so neither the words nor anything beside them moves and
        // the words scroll inside the room, clipped at the lines they hold:
        // on the box's edge, the ring was drawn over the first column of
        // letters and the first line's tops. The room is a Button ring's,
        // snapped to device pixels as File History's failed message snaps
        // it, so it is the same whole pixels on every side at any scale.
        let room = window.pixel_snap(crate::appearance::button_ring_room(cx));
        div()
            .debug_selector(|| "operation-error-box".into())
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .mx(-room)
            .my(-room)
            .p(room)
            .child(native_accessibility::recorded(summary))
            .children(ring)
            .into_any_element()
    }

    /// Follows the refusal's box as the frame is built, before anything
    /// reads focus: a refusal the box shows notes, as it is first drawn, the
    /// control focus rests on, the one the person pressed, which a refusal
    /// replacing it while the box holds focus keeps; and focus the box holds
    /// as it goes, a line Git answered or nothing taking the refusal's place,
    /// moves in this frame to that control while a frame draws it, else to
    /// the shown mode's own list, which the window names as its pane, else
    /// to the window's root, as a closing modal's focus does
    /// (`GitTurtle::modal_return_target`), so the move is heard once, on the
    /// control, and focus is never left on the box no frame draws. Gone
    /// under a dialog or sheet opened from it, the box keeps its control
    /// until the modal closes and gives focus back to it, which then moves
    /// on to the control: let go under the modal, the control was lost and
    /// focus went to the list. The box is kept while
    /// the window draws ([`RefusalBox::kept`]), so the next refusal's box is
    /// the same Tab stop, whatever came before it, and opens at its top.
    pub(super) fn return_refusal_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kept = RefusalBox::kept(window, cx);
        let in_box = kept.focus.is_focused(window);
        let shown = match &self.operation_error {
            Some(error) if error.whole && self.page == AppPage::Repository => {
                Some((self.error_refusals, error.banner()))
            }
            _ => None,
        };
        if let Some(refusal) = shown {
            let mut noted = kept.refused_on.borrow_mut();
            if noted.as_ref().is_none_or(|(drawn, _)| *drawn != refusal) {
                let control = if in_box {
                    noted.take().and_then(|(_, control)| control)
                } else {
                    self.saved_focus(window.focused(cx))
                        .map(|control| control.downgrade())
                };
                *noted = Some((refusal, control));
            }
            return;
        }
        kept.scroll.replace(None);
        // Kept while a dialog or sheet is open: one opened from the box gives
        // focus back to it as it closes, and the control is where it goes on.
        if window.has_active_dialog(cx) || window.has_active_sheet(cx) {
            return;
        }
        let control = kept
            .refused_on
            .take()
            .and_then(|(_, control)| control?.upgrade());
        if in_box {
            self.modal_return_target(control.as_ref(), window)
                .focus(window, cx);
        }
    }
}

impl GitTurtle {
    /// What the status line says on this page before it gives way: the
    /// status bar draws it and its fitting measures it
    /// ([`Self::fit_status_bar`]). The project pane's held-back note, while
    /// it is fresh, takes the page's status's place, after a read's error
    /// and a write's fresh outcome (`GitTurtle::project_pane_note_line`).
    pub(super) fn status_text(&self) -> &str {
        if let Some(note) = self.project_pane_note_line() {
            return note;
        }
        if let Some(reason) = self.github_refusal_line() {
            return reason;
        }
        match self.page {
            AppPage::Projects => "Open a project or start a new repository",
            AppPage::Settings => "Appearance and layout preferences",
            AppPage::Repository => self.status_line(),
        }
    }

    /// The status text's line that the status line draws before its parts
    /// give way, the one place that decides it ([`first_status_line`]).
    pub(super) fn status_first_line(&self) -> StatusLine<'_> {
        let text = self.status_text();
        first_status_line(text, self.status_parts.ends_in(text))
    }

    /// The keyboard hints as the status bar draws them
    /// ([`Self::fit_status_bar`]), or none where they gave way.
    #[cfg(test)]
    pub(crate) fn status_hints(&self, window: &mut Window, cx: &mut App) -> Option<String> {
        let plan = self.frame_plan(window, cx);
        (self.fit_status_bar(plan, window, cx).hints).map(|hints| hints.to_string())
    }

    /// The header plan this window's frame works out
    /// ([`Self::header_plan`]), none off the Repository page.
    #[cfg(test)]
    pub(super) fn frame_plan(&self, window: &Window, cx: &App) -> Option<HeaderPlan> {
        (self.page == AppPage::Repository)
            .then(|| self.header_plan(self.chrome(window, cx), window))
    }

    /// The keyboard hints at the status bar's right, each key with what it
    /// does: the page's, or, under a modal dialog or sheet, those of the
    /// dialog control holding focus, which has keys of its own, or none. The
    /// page's keys do not reach the page beneath a modal, so its hints never
    /// show there. The status bar finds its measured hints by what they
    /// follow from ([`Self::hints_for`]) and builds them only for widths it
    /// has not kept, so only tests build them each time.
    #[cfg(test)]
    pub(crate) fn key_hints(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<shortcuts::KeyHints> {
        self.hints_for(window, cx).map(HintsFor::hints)
    }

    /// What the keyboard hints follow from now ([`HintsFor`]), or none
    /// under a modal dialog or sheet whose focused control has no keys of
    /// its own.
    pub(super) fn hints_for(&self, window: &mut Window, cx: &mut App) -> Option<HintsFor> {
        if window.has_active_dialog(cx) || window.has_active_sheet(cx) {
            return self.dialog_hints.focused(window).map(HintsFor::Dialog);
        }
        Some(match self.page {
            AppPage::Settings => HintsFor::Settings,
            AppPage::Projects => HintsFor::Projects,
            AppPage::Repository => self
                .partial_line_keys(window, cx)
                .map_or(HintsFor::Repository(self.mode), HintsFor::PartialLines),
        })
    }

    /// Whether the shown diff's text holds focus with its per-line
    /// checkboxes, and then whether they unstage
    /// (`diff_view::DiffView::line_keys`): Space selects lines there, but
    /// for while a partial write runs, when it selects nothing.
    pub(super) fn partial_line_keys(&self, window: &Window, cx: &App) -> Option<bool> {
        let Some(ShownText::Editor(editor)) = self.shown_text() else {
            return None;
        };
        let view = self
            .patch_view
            .as_ref()
            .filter(|_| self.patch_editor.as_ref() == Some(editor))?
            .read(cx);
        view.line_keys(window, cx)
            .filter(|_| !view.partial_suspended())
    }

    /// How the status bar lays out in this window, in the one responsive
    /// order (DESIGN.md), decided before layout from the interface font so
    /// no frame shows a part of it cut. What keeps its room, first to last:
    /// the local refresh warning and its Refresh, whole; a write's fresh
    /// outcome ([`Self::fresh_outcome`]), whole in the status line, or else
    /// the status line's ellipsis, so the line is never cut, and the room of
    /// the Cancel a running write's status brings where it takes the line's
    /// place ([`OperationPlace::StatusBar`]), kept only in a Repository frame
    /// whose `plan` lets a write's status come there
    /// ([`HeaderPlan::bar_room`]); the keyboard hints, whole, else their keys
    /// alone ("↑↓ · Enter"), else fewer keys, Escape the last to go
    /// (`shortcuts::KeyHints::giving_way`), else none, with
    /// any spare hints after them, whole, only where the status line keeps
    /// its whole text beside them (Keyboard Shortcuts' page and end keys,
    /// `shortcuts::KeyHints::spare`); the status line's own text, in the
    /// room left, keeps its whole parts that fit, the last leaving first,
    /// so a measured timing reads whole or leaves whole, its first part
    /// ending in an ellipsis where even that does not fit
    /// ([`status_parts_end`]); and
    /// Details… keeps its label unless the labelled warning would leave the
    /// status line, beside any room kept for Cancel, less than it keeps with
    /// every hint gone, where it becomes its icon. At 18 pt in a 461 × 490
    /// half tile the whole hints cut "Up to date with origin · nothing new"
    /// to "Up to date with ori…", and with the watcher unable to start the
    /// warning pushed them past the window's edge, cut mid-glyph at 18 pt in
    /// windows up to 821 px wide. The bar spans the window's body as it is
    /// laid out ([`body_size`]).
    pub(super) fn fit_status_bar(
        &self,
        plan: Option<HeaderPlan>,
        window: &mut Window,
        cx: &mut App,
    ) -> StatusFit {
        let bar_room = plan.is_some_and(|plan| plan.bar_room);
        let carried = self.bar_operation(plan).is_some();
        self.fit_status_bar_in(body_size(window).width, bar_room, carried, window, cx)
    }

    /// A running write's status where the header's rows have no room for it,
    /// which the status bar draws in its line's place
    /// ([`OperationPlace::StatusBar`]): the bar and its fitting read it alike.
    pub(super) fn bar_operation(&self, plan: Option<HeaderPlan>) -> Option<&'static str> {
        self.operation_shown()
            .filter(|_| plan.is_some_and(|plan| plan.operation.place == OperationPlace::StatusBar))
    }

    /// [`Self::fit_status_bar`] for a bar `width` wide that keeps Cancel's
    /// room beside its line where `bar_room`, its line taken by a running
    /// write's status where `carried` ([`Self::bar_operation`]); the width
    /// walks fit it at widths of their choosing.
    pub(super) fn fit_status_bar_in(
        &self,
        width: Pixels,
        bar_room: bool,
        carried: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> StatusFit {
        let hints = self.hints_for(window, cx);
        let warning = self.page == AppPage::Repository && self.automatic.watch_warning().is_some();
        let rem = window.rem_size();
        // The bar's `px_3` and `gap_2`, and its 5 px dot.
        let (inset, gap) = (window.pixel_snap(rem * 0.75), window.pixel_snap(rem * 0.5));
        let mut room = width - inset * 2. - px(5.) - gap;
        // Where a write's status can come to the bar, as one the header has
        // no room for does (`OperationPlace::StatusBar`), the line keeps
        // Cancel's room beside it, whether or not a write runs: its coming
        // moves nothing. Elsewhere the hints and Details… keep that room.
        let cancel = if bar_room {
            gap + window.pixel_snap(appearance::ui_size(WATCH_CONTROL))
        } else {
            px(0.)
        };
        room -= cancel;
        STATUS_WIDTHS.with_borrow_mut(|cache| {
            let key = (
                LineKey::current(window),
                window.scale_factor().to_bits(),
                hints,
            );
            // The hints themselves are built only for widths not kept.
            let widths = cache.get(key, |(_, _, hints)| {
                let hints =
                    hints.map_or_else(|| shortcuts::KeyHints::new(Vec::new()), HintsFor::hints);
                self.status_widths(&hints, window)
            });
            // What the line draws of the status text, a fresh outcome's
            // included, before its parts give way. The project pane's
            // held-back note is fresh feedback too, kept whole as it is. A
            // running write's status in the line's place draws neither, so
            // keeps no room for them.
            let first = self.status_first_line();
            let fresh = !carried
                && (self.project_pane_note_line().is_some()
                    || self.github_refusal_line().is_some()
                    || self.fresh_outcome().is_some());
            let line = if fresh {
                status_line_width(&STATUS_OUTCOME, first.text, window, || {
                    #[cfg(test)]
                    STATUS_OUTCOME_MEASURED.with(|measured| measured.set(measured.get() + 1));
                    let weight = window.text_style().font_weight;
                    laid_out_text_width(
                        shaped_width(first.text, appearance::ui_text(10.), weight, window),
                        window,
                    )
                }) + first.ellipsis_room(widths.ellipsis)
            } else {
                widths.ellipsis
            };
            let mut details_icon = false;
            if warning {
                details_icon = room - gap - widths.warning < line;
                room -= gap
                    + if details_icon {
                        widths.warning_compact
                    } else {
                        widths.warning
                    };
            }
            // Spare hints come whole, before the others' whole form, only
            // where the status line keeps the whole line it draws beside
            // them and no write's status takes its place: they give way
            // first. A write whose status the header draws leaves the line
            // its text, and the hints with it; they once hid through every
            // write.
            let spare = widths.spare.as_ref().filter(|(_, width)| {
                !carried
                    && whole_status_width(first.text, window)
                        + first.ellipsis_room(widths.ellipsis)
                        + gap
                        + *width
                        <= room
            });
            let hints = spare.or_else(|| {
                widths
                    .forms
                    .iter()
                    .find(|(_, width)| line + gap + *width <= room)
            });
            // The status line's own text, where neither a fresh outcome nor
            // a write's status takes its place, keeps the whole parts of the
            // line it draws that fit the box the warning and the hints leave
            // it, Cancel's room with it while no write comes there.
            let parts = (!carried && !fresh)
                .then(|| {
                    let hints = hints.map_or(px(0.), |(_, width)| {
                        // Laid out already (`status_widths`).
                        gap + *width
                    });
                    status_parts_end(first, room + cancel - hints, widths.ellipsis, window)
                })
                .flatten();
            StatusFit {
                hints: hints.map(|(form, _)| form.clone()),
                details_icon,
                parts,
            }
        })
    }

    /// The status line's text as the bar draws it for `fit`: the whole parts
    /// of the line it draws that fit ([`status_parts_end`]), or all of that
    /// line ([`first_status_line`]), ending in an ellipsis where a line
    /// break inside its part ends it, the spaces and a clause's punctuation
    /// before the ellipsis trimmed (DESIGN.md), and within the bound its
    /// accessible value keeps (`native_accessibility::bounded_accessible_text`),
    /// the ellipsis after it. Built only when the status or its fit changes
    /// (`GitTurtle::render_status_line`).
    pub(super) fn status_line_drawn_text(&self, fit: &StatusFit) -> SharedString {
        let line = self.status_first_line();
        let shown = fit.parts.map_or(line.text, |end| &line.text[..end]);
        let shown = gitturtle_core::strip_bidi_controls(shown);
        let bounded = native_accessibility::bounded_accessible_text(shown.as_ref());
        // A line longer than the bound ends in the bound's ellipsis.
        if !line.ellipsis || bounded.len() < shown.len() {
            return bounded;
        }
        let kept = crate::text_cut::trim_end_clusters(shown.as_ref(), |c| {
            c.is_whitespace() || ".,;:".contains(c)
        });
        format!("{kept}…").into()
    }

    /// Sets the status to `parts` joined, a part of which comes from user
    /// text that can hold [`STATUS_SEPARATOR`] itself, as a path can: the
    /// line gives way only where they end ([`StatusParts`]).
    pub(crate) fn set_status_parts(&mut self, parts: &[&str]) {
        let parts = StatusParts::join(parts);
        self.status.clone_from(&parts.text);
        self.status_parts = parts;
    }

    /// The status line, `line`, drawing the status text as `fit` keeps it
    /// ([`Self::status_line_drawn_text`]), never more than one line of it,
    /// its accessible value the whole text, both kept across frames for the
    /// status and its fit ([`KeptStatusText`]). Where the line drops a part
    /// or a line or ends in an ellipsis, a hover shows the whole text in the
    /// app's tooltip, after the shared tooltip delay; a line drawn whole has
    /// none, as a whole label has none. The tooltip
    /// shows the text's first lines, within the bound a dialog's error line
    /// keeps (`tags::error_tooltip`), since a read's error can carry Git's
    /// whole report. Whether the line is shortened is decided as each frame
    /// lays it out, its text, width and text size together
    /// ([`StatusLaidOut`]), and the tooltip, asked for as a hover's delay
    /// ends, shows what the latest frame decided, with that frame's text: a
    /// status that changes, or a resize, during the delay is answered for
    /// the line drawn last. Decided from the frame the hover began in, it
    /// showed the old text, or a tooltip for a line drawn whole since. A
    /// tooltip already shown keeps its text until the pointer leaves the
    /// line, as macOS keeps one, and the next hover shows the new text. The
    /// rule is the error lines': a person who reads the shortened line can
    /// still read all of it, and nothing drawn moves.
    pub(super) fn render_status_line(
        &self,
        line: Div,
        fit: &StatusFit,
        window: &mut Window,
        cx: &mut App,
    ) -> native_accessibility::StaticText<Stateful<Div>> {
        let raw_text = self.status_text();
        let text = gitturtle_core::strip_bidi_controls(raw_text);
        let first = self.status_first_line();
        // The texts built for the status and its fit, kept across frames,
        // so a frame that draws the same status builds and copies neither.
        let kept = window
            .use_keyed_state(ElementId::from("status-line/text"), cx, |_, _| {
                std::rc::Rc::new(std::cell::RefCell::new(None::<KeptStatusText>))
            })
            .read(cx)
            .clone();
        let (whole, drawn) = {
            let mut kept = kept.borrow_mut();
            if !kept
                .as_ref()
                .is_some_and(|kept| kept.is(text.as_ref(), fit.parts))
            {
                #[cfg(test)]
                STATUS_TEXT_BUILT.with(|built| built.set(built.get() + 1));
                let whole = native_accessibility::bounded_accessible_text(text.as_ref());
                // The whole text is drawn where it is one line and no part
                // gives way, without a copy of its own.
                let drawn = if fit.parts.is_none() && first.text.len() == raw_text.len() {
                    whole.clone()
                } else {
                    self.status_line_drawn_text(fit)
                };
                *kept = Some(KeptStatusText {
                    whole,
                    parts: fit.parts,
                    drawn,
                });
            }
            let kept = kept.as_ref().expect("the status line's texts, kept above");
            (kept.whole.clone(), kept.drawn.clone())
        };
        #[cfg(test)]
        STATUS_DRAWN.with_borrow_mut(|last| *last = Some(drawn.clone()));
        // How the line was laid out last, which its prepaint records, kept
        // across frames so the hover a frame began reads the latest.
        let laid_out = window
            .use_keyed_state(ElementId::from("status-line/laid-out"), cx, |_, _| {
                std::rc::Rc::new(std::cell::RefCell::new(None::<StatusLaidOut>))
            })
            .read(cx)
            .clone();
        let recorded = laid_out.clone();
        // A part or a line of the text the line does not draw.
        let dropped = fit.parts.is_some() || !first.whole;
        let text = whole.clone();
        let measured = drawn.clone();
        native_accessibility::static_text(
            line.on_children_prepainted(move |bounds, window, _| {
                // The size the bar draws the line at and `whole_status_width`
                // measures it at, read without the window's text style, which
                // builds a default style, an allocation, at every read: a
                // steady frame reads nothing more. A miss measures inside the
                // line's own text style, so its font measures it.
                let size = crate::appearance::ui_text(10.);
                let mut laid = recorded.borrow_mut();
                let Some(width) = bounds.first().map(|line| line.size.width) else {
                    *laid = None;
                    return;
                };
                if !laid
                    .as_ref()
                    .is_some_and(|laid| laid.is(&text, width, size, dropped))
                {
                    *laid = Some(StatusLaidOut {
                        // A dropped part or line is never drawn, and a text
                        // wider than its line ends in an ellipsis.
                        cut: dropped || whole_status_width(&measured, window) > width,
                        text: text.clone(),
                        width,
                        size,
                        dropped,
                    });
                }
                #[cfg(test)]
                if let Some(laid) = laid.as_ref() {
                    STATUS_CUT.with_borrow_mut(|last| *last = Some((laid.text.clone(), laid.cut)));
                }
            })
            .id("status-line")
            .truncate()
            .tooltip(move |window, cx| {
                let shown = laid_out
                    .borrow()
                    .as_ref()
                    .filter(|laid| laid.cut)
                    .map(|laid| crate::tags::error_tooltip(&laid.text));
                match shown {
                    Some(shown) => {
                        #[cfg(test)]
                        STATUS_TOOLTIP.with_borrow_mut(|last| *last = Some(shown.clone()));
                        gpui_kit::component::tooltip::Tooltip::new(shown).build(window, cx)
                    }
                    // Nothing to add to a whole line: an empty view, drawn
                    // as nothing.
                    None => cx.new(|_| gpui::EmptyView).into(),
                }
            })
            .child(drawn),
            whole,
        )
    }

    /// The status line's text as the status bar draws it
    /// ([`Self::status_line_drawn_text`]).
    #[cfg(test)]
    pub(crate) fn status_line_drawn(&self, window: &mut Window, cx: &mut App) -> String {
        let plan = self.frame_plan(window, cx);
        let fit = self.fit_status_bar(plan, window, cx);
        self.status_line_drawn_text(&fit).to_string()
    }

    /// What [`Self::fit_status_bar`] measures for `hints`.
    pub(super) fn status_widths(
        &self,
        hints: &shortcuts::KeyHints,
        window: &Window,
    ) -> StatusWidths {
        #[cfg(test)]
        STATUS_MEASURED.with(|measured| measured.set(measured.get() + 1));
        // Each as layout lays it out, rounded once, as the status line's own
        // text is (`whole_status_width`): rounded to a whole pixel only, a
        // hint form at scale 1.5 measured up to a device pixel less than the
        // parts fit took it to be.
        let weight = window.text_style().font_weight;
        let text = |text: &str| {
            laid_out_text_width(
                shaped_width(text, appearance::ui_text(10.), weight, window),
                window,
            )
        };
        let gap = window.pixel_snap(window.rem_size() * 0.5);
        let lead = text(WATCH_WARNING)
            + gap
            + self.labelled_width(text(WATCH_REFRESH), false, window)
            + gap;
        let measured = |form: String| {
            let width = text(&form);
            (SharedString::from(form), width)
        };
        StatusWidths {
            spare: (!hints.spare.is_empty()).then(|| measured(hints.whole())),
            forms: hints.giving_way().into_iter().map(measured).collect(),
            warning: lead + self.labelled_width(text(WATCH_DETAILS), false, window),
            warning_compact: lead + window.pixel_snap(appearance::ui_size(WATCH_CONTROL)),
            ellipsis: text("…"),
        }
    }
}

thread_local! {
    /// A fresh outcome in the status line (`GitTurtle::fit_status_bar`),
    /// kept as [`STATUS_TEXT`] keeps the line's whole text, for each
    /// outcome, font, size and scale factor drawn lately: one slot made two
    /// windows, each with its own outcome, measure theirs again on each
    /// other's frames.
    pub(super) static STATUS_OUTCOME: StatusLineWidths = const { RefCell::new(Measured::new()) };
    /// The status line's whole text where it has no parts, measured where
    /// spare keyboard hints ask whether it keeps it
    /// (`GitTurtle::fit_status_bar`) or a hover whether it is drawn whole
    /// (`whole_status_width`), for each text, font, size and scale factor
    /// drawn lately, so windows drawn in turn keep their own, as
    /// [`STATUS_WIDTHS`] does. One slot, shared by every window, measured
    /// each window's line again on the other's frames while Keyboard
    /// Shortcuts was open in both.
    pub(super) static STATUS_TEXT: StatusLineWidths = const { RefCell::new(Measured::new()) };
    /// The laid-out widths of the status line's leading whole parts, each
    /// with the byte where it ends, and its whole width (`status_parts_end`),
    /// kept for each text, font, size and scale factor drawn lately, as
    /// [`STATUS_TEXT`] keeps a text's without parts; the spare hints and a
    /// hover read a text's whole width with parts here.
    pub(super) static STATUS_PARTS: StatusPartWidths = const { RefCell::new(Measured::new()) };
    /// [`StatusWidths`] for the keyboard hints (by what they follow from,
    /// [`HintsFor`]), font, sizes and scale factor drawn lately, so the
    /// windows, pages and text sizes drawn in turn keep their own; its gaps
    /// and the warning's controls snap to the window's device pixels.
    pub(super) static STATUS_WIDTHS: RefCell<Measured<StatusWidthsKey, StatusWidths>> =
        const { RefCell::new(Measured::new()) };
    /// Back's tooltip on the Settings page with the label it reads
    /// ([`settings_back_tooltip`]).
    static SETTINGS_BACK_TOOLTIP: RefCell<Option<(&'static str, SharedString)>> =
        const { RefCell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// How many times the status bar's keyboard hints were built
    /// ([`HintsFor::hints`]), for a test.
    pub(super) static KEY_HINTS_BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times Settings' Back tooltip was formatted
    /// ([`settings_back_tooltip`]), for a test.
    pub(super) static SETTINGS_BACK_TOOLTIP_FORMATTED: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
    pub(super) static STATUS_MEASURED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times the status line's whole text was measured for spare
    /// hints ([`STATUS_TEXT`]), for a test.
    pub(crate) static STATUS_TEXT_MEASURED: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
    /// How many times a fresh outcome was measured ([`STATUS_OUTCOME`]),
    /// for a test.
    pub(super) static STATUS_OUTCOME_MEASURED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// What the status line's tooltip last showed
    /// (`GitTurtle::render_status_line`), for a test.
    pub(super) static STATUS_TOOLTIP: RefCell<Option<SharedString>> = const { RefCell::new(None) };
    /// What the status line was last given to draw
    /// (`GitTurtle::render_status_line`), for a test.
    pub(super) static STATUS_DRAWN: RefCell<Option<SharedString>> = const { RefCell::new(None) };
    /// The text the status line was last laid out with and whether it was
    /// cut there ([`StatusLaidOut`]), for a test.
    pub(super) static STATUS_CUT: RefCell<Option<(SharedString, bool)>> = const { RefCell::new(None) };
    /// How many times the status line built its texts ([`KeptStatusText`]),
    /// for a test.
    pub(super) static STATUS_TEXT_BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
