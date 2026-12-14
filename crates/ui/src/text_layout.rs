//! Shared text measurement, truncation, phrase wrapping, and device-pixel
//! layout helpers.

use crate::{appearance, shortcuts};
use gpui_kit::*;
use std::cell::RefCell;

/// `length`, a sum of lengths on device pixels, on its whole device pixel,
/// without the float error the sum leaves, so a sum that fills a room on
/// device pixels exactly compares equal to it.
pub fn on_device_pixel(length: Pixels, window: &Window) -> Pixels {
    on_device_pixel_at(length, window.scale_factor())
}

/// [`on_device_pixel`] on a display of `scale`.
pub fn on_device_pixel_at(length: Pixels, scale: f32) -> Pixels {
    px((f32::from(length) * scale).round() / scale)
}

/// The most of `0..count` for which `fits`, which holds for every number
/// below one it holds for; `None` where it holds for none.
fn most_that_fit(count: usize, fits: impl Fn(usize) -> bool) -> Option<usize> {
    if count == 0 || !fits(0) {
        return None;
    }
    let (mut low, mut high) = (0, count - 1);
    while low < high {
        let middle = (low + high).div_ceil(2);
        if fits(middle) {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    Some(low)
}

/// A path elided to fit `room` as `width` measures a line: whole where it
/// fits, else its top directory, "…/" and as many of its nearest whole
/// directories before the name as fit ("crates/…/src/views.rs",
/// "crates/…/views.rs"); where not even the top directory fits whole beside
/// the name, as much of its start as fits before "…" ("ass…/turtle.png"),
/// down to "…/" and the name. Where not even that fits, the name alone,
/// elided in its middle where it does not fit either ([`name_middle`]). It
/// cuts only at a separator or between graphemes, so an accent stays on its
/// letter, a flag stays whole and a name that is not UTF-8 keeps the
/// replacement characters its display shows. An absolute path's root belongs
/// to its top directory, so the header's repository path keeps "/tmp"
/// ("/tmp/…/compact").
pub fn path_tail(path: &str, room: Pixels, width: impl Fn(&str) -> Pixels) -> String {
    use unicode_segmentation::UnicodeSegmentation as _;
    if width(path) <= room {
        return path.to_owned();
    }
    let Some(slash) = path.rfind('/') else {
        return name_middle(path, room, &width);
    };
    let (directory, name) = path.split_at(slash);
    let root = usize::from(directory.starts_with('/'));
    let (top, between) = directory.split_at(
        directory[root..]
            .find('/')
            .map_or(directory.len(), |at| at + root),
    );
    // The nearest whole directories after the top one, the most first, then
    // none of them.
    let nearest = between
        .match_indices('/')
        .skip(1)
        .map(|(separator, _)| separator);
    for from in nearest.chain((!between.is_empty()).then_some(between.len())) {
        let shown = format!("{top}/…{}{name}", &between[from..]);
        if width(&shown) <= room {
            return shown;
        }
    }
    // The top directory's first `keep` characters before "…", whole
    // graphemes, so an accent or a flag is never split.
    let starts: Vec<usize> = top.grapheme_indices(true).map(|(at, _)| at).collect();
    let shown = |keep: usize| format!("{}…{name}", &top[..starts[keep]]);
    match most_that_fit(starts.len(), |keep| width(&shown(keep)) <= room) {
        Some(keep) => shown(keep),
        None => name_middle(&name[1..], room, &width),
    }
}

/// The header's repository path in `room`, as `width` measures a line:
/// elided as [`path_tail`] elides a path, but never down to its last
/// component alone, since the name line above already shows the name.
/// Where "…/" and the last component no longer fit, the top directory, an
/// absolute path's root with it, stays whole and the component is elided in
/// its middle in the room it leaves ([`name_middle`]), "/tmp/gitt…qa87", or
/// "/home/…/GitT…urtle" past directories between; where the top directory
/// leaves the component less than its first character and "…", "…/" stands
/// for the directories ("…/gitt…qa87"); and only where not even that fits,
/// what `path_tail` gives. Kept to the component alone, the line read as a
/// second elided name beneath the name and lost "/tmp" (decided 2026-11-02,
/// QA-87 #14).
pub fn location_tail(path: &str, room: Pixels, width: impl Fn(&str) -> Pixels) -> String {
    let shown = path_tail(path, room, &width);
    // `path_tail` keeps a separator wherever it keeps a directory.
    let Some(slash) = path.rfind('/').filter(|_| !shown.contains('/')) else {
        return shown;
    };
    let (directory, name) = (&path[..slash], &path[slash + 1..]);
    let root = usize::from(directory.starts_with('/'));
    let top = directory[root..]
        .find('/')
        .map_or(directory.len(), |at| at + root);
    let between = if top < directory.len() { "…/" } else { "" };
    let kept = format!("{}/{between}", &directory[..top]);
    for prefix in [kept.as_str(), "…/"] {
        let elided = name_middle(name, room - width(prefix), &width);
        let line = format!("{prefix}{elided}");
        if elided != name && width(&line) <= room {
            return line;
        }
    }
    shown
}

/// A file name in `room`, as `width` measures a line: whole where it fits,
/// else elided in its middle as macOS elides a name, its start and its
/// extension kept around "…" with as much of the rest of the name as fits,
/// the start taking the odd character ("Reposito…Sidebar.tsx"). The
/// extension runs from the last dot, unless that dot starts the name. Where
/// not even the name's first character, "…" and the extension fit, the name
/// whole, which the line's own middle elision cuts ([`ellipsis_middle`]).
pub fn name_middle(name: &str, room: Pixels, width: &impl Fn(&str) -> Pixels) -> String {
    use unicode_segmentation::UnicodeSegmentation as _;
    if width(name) <= room {
        return name.to_owned();
    }
    let dot = name.rfind('.').filter(|dot| *dot > 0).unwrap_or(name.len());
    let (stem, extension) = name.split_at(dot);
    let starts: Vec<usize> = stem.grapheme_indices(true).map(|(at, _)| at).collect();
    let count = starts.len();
    // `keep` of the stem's characters, whole graphemes, the larger half from
    // its start.
    let shown = |keep: usize| {
        let front = starts.get(keep.div_ceil(2)).copied().unwrap_or(stem.len());
        let back = starts.get(count - keep / 2).copied().unwrap_or(stem.len());
        format!("{}…{}{extension}", &stem[..front], &stem[back..])
    };
    // At least the name's first character.
    most_that_fit(count.saturating_sub(1), |more| {
        width(&shown(more + 1)) <= room
    })
    .map_or_else(|| name.to_owned(), |more| shown(more + 1))
}

/// Text laid out to end in an ellipsis can be 1 device pixel wider than the
/// width the text system shaped it at; where its box is laid out to that
/// rounded width, GPUI clips the line at the box's edge, which clips the
/// last glyph and replaces it with no ellipsis, or leaves a trailing space
/// past the end. One pixel of trailing padding, inside the box's clip,
/// holds what the rounding leaves out, so the line fits its box whole or
/// ends in an ellipsis inside it.
pub const ELLIPSIS_SLACK: f32 = 1.;

/// One line that fits its box whole or ends in an ellipsis inside it at a
/// character boundary, never cut by the box's side ([`ELLIPSIS_SLACK`]).
pub fn ellipsis_end<E: Styled>(element: E) -> E {
    element.truncate().pr(px(ELLIPSIS_SLACK))
}

/// [`ellipsis_end`] eliding the line's middle, as macOS elides a file name,
/// so a name keeps its start and its extension.
pub fn ellipsis_middle<E: Styled>(element: E) -> E {
    element
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_middle()
        .pr(px(ELLIPSIS_SLACK))
}

/// The key of a cached line width: the window's font, interface scale and
/// `rem` size. A change in any of these (switching the interface font or
/// scale, or resizing) invalidates cached text measurements.
#[derive(Clone, PartialEq)]
pub struct LineKey {
    font: Font,
    scale: u32,
    rem: u32,
}

thread_local! {
    /// The key and line height the window's root render read as it began,
    /// which every [`LineKey::current`] and [`LineKey::line_height`] for that
    /// window shares until the render ends ([`LineKey::frame`]).
    static FRAME_LINE: RefCell<Option<(gpui::WindowId, LineKey, DefiniteLength)>> =
        const { RefCell::new(None) };
}

impl LineKey {
    /// The key a line laid out now takes. Within the window's root render
    /// it is the one that render read as it began ([`Self::frame`]):
    /// nothing a render does nests the text style it reads, which only its
    /// elements' layout does (the limit is the type's), and reading that
    /// style builds GPUI's default font features, an allocation, at every
    /// read, which the tab strip once made on every frame however little
    /// changed. Anywhere else, as in a view drawn inside the window or an
    /// element's prepaint, whose ancestors may set another font, it reads
    /// the window's text style.
    #[cfg_attr(any(test, feature = "test-support"), track_caller)]
    pub fn current(window: &Window) -> Self {
        let window_id = window.window_handle().window_id();
        let shared = FRAME_LINE.with_borrow(|frame| {
            frame
                .as_ref()
                .filter(|(drawn, ..)| *drawn == window_id)
                .map(|(_, key, _)| key.clone())
        });
        #[cfg(any(test, feature = "test-support"))]
        line_key_reads::current(shared.is_some(), std::panic::Location::caller());
        shared.unwrap_or_else(|| Self::read(window))
    }

    /// The line height interface text takes, as a length its text size
    /// resolves, shared as [`Self::current`] shares the key: within the
    /// window's root render the one that render read with its key as it
    /// began ([`Self::frame`]), anywhere else the window's text style's.
    #[cfg_attr(any(test, feature = "test-support"), track_caller)]
    pub fn line_height(window: &Window) -> DefiniteLength {
        let window_id = window.window_handle().window_id();
        let shared = FRAME_LINE.with_borrow(|frame| {
            frame
                .as_ref()
                .filter(|(drawn, ..)| *drawn == window_id)
                .map(|(.., line_height)| *line_height)
        });
        #[cfg(any(test, feature = "test-support"))]
        line_key_reads::line_height(shared.is_some(), std::panic::Location::caller());
        shared.unwrap_or_else(|| window.text_style().line_height)
    }

    /// The key the window's text style gives now.
    fn read(window: &Window) -> Self {
        Self::of(&window.text_style(), window)
    }

    /// The key `style`, the window's text style, gives.
    fn of(style: &gpui::TextStyle, window: &Window) -> Self {
        Self {
            font: style.font(),
            scale: appearance::ui_scale().to_bits(),
            rem: f32::from(window.rem_size()).to_bits(),
        }
    }

    /// Reads the key and the line height once for the window's root render,
    /// in one read of the window's text style; the render holds the returned
    /// guard for its whole body: every [`Self::current`] and
    /// [`Self::line_height`] for the window shares them until the guard
    /// drops, and what was shared before comes back as it drops.
    pub fn frame(window: &Window) -> FrameLine {
        let style = window.text_style();
        let key = Self::of(&style, window);
        #[cfg(any(test, feature = "test-support"))]
        line_key_reads::frame();
        FrameLine(FRAME_LINE.replace(Some((
            window.window_handle().window_id(),
            key,
            style.line_height,
        ))))
    }
}

/// Test-only: how the line keys a stretch of frames took were read, for the
/// [`LineKey::current`] calls in one source file a test watches: the root
/// renders' reads ([`LineKey::frame`]), and the watched calls that shared
/// a root render's key or read the window's text style for their own, an
/// allocation each. It counts without allocating, so a test that counts
/// allocations can count reads too.
#[cfg(any(test, feature = "test-support"))]
pub mod line_key_reads {
    use std::cell::Cell;

    /// What [`take`] returns.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Reads {
        /// The root renders' reads.
        pub frames: usize,
        /// The watched calls that shared a root render's key.
        pub shared: usize,
        /// The watched calls that read their own.
        pub read: usize,
    }

    thread_local! {
        static WATCHED: Cell<Option<&'static str>> = const { Cell::new(None) };
        static READS: Cell<Reads> = const {
            Cell::new(Reads { frames: 0, shared: 0, read: 0 })
        };
    }

    /// Counts from now the reads of the calls in the source file whose path
    /// ends with `file`, and the root renders'.
    pub fn watch(file: &'static str) {
        WATCHED.set(Some(file));
        READS.set(Reads::default());
    }

    /// The reads counted since [`watch`] or the last take, which stops
    /// nothing.
    pub fn take() -> Reads {
        READS.replace(Reads::default())
    }

    /// Stops counting.
    pub fn stop() {
        WATCHED.set(None);
        READS.set(Reads::default());
    }

    pub(super) fn frame() {
        if WATCHED.get().is_some() {
            READS.set(Reads {
                frames: READS.get().frames + 1,
                ..READS.get()
            });
        }
    }

    pub(super) fn current(shared: bool, caller: &std::panic::Location<'_>) {
        if WATCHED
            .get()
            .is_some_and(|file| caller.file().ends_with(file))
        {
            let mut reads = READS.get();
            if shared {
                reads.shared += 1;
            } else {
                reads.read += 1;
            }
            READS.set(reads);
        }
    }

    thread_local! {
        /// The line heights read ([`super::LineKey::line_height`]): those
        /// that shared a root render's, and those that read the window's
        /// text style for their own.
        static LINE_HEIGHTS: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    }

    /// The line heights read since the last take, wherever they were read:
    /// how many shared a root render's and how many read their own.
    pub fn take_line_heights() -> (usize, usize) {
        LINE_HEIGHTS.replace((0, 0))
    }

    thread_local! {
        /// The lines in `views.rs` of the calls that shared a root render's
        /// line height, each with how often, kept without allocating.
        static SHARED_CALLERS: Cell<[(u32, u32); 8]> = const { Cell::new([(0, 0); 8]) };
    }

    /// The lines in `views.rs` of the calls that shared a root render's line
    /// height since the last take.
    pub fn take_shared_callers() -> Vec<u32> {
        (SHARED_CALLERS.replace([(0, 0); 8]).into_iter())
            .filter(|(_, count)| *count > 0)
            .map(|(line, _)| line)
            .collect()
    }

    pub(super) fn line_height(shared: bool, caller: &std::panic::Location<'_>) {
        let (kept, read) = LINE_HEIGHTS.get();
        LINE_HEIGHTS.set(if shared {
            (kept + 1, read)
        } else {
            (kept, read + 1)
        });
        if shared
            && (caller.file().ends_with("views.rs")
                || WATCHED
                    .get()
                    .is_some_and(|file| caller.file().ends_with(file)))
        {
            let mut callers = SHARED_CALLERS.get();
            if let Some(slot) = callers
                .iter_mut()
                .find(|(line, count)| *line == caller.line() || *count == 0)
            {
                *slot = (caller.line(), slot.1 + 1);
            }
            SHARED_CALLERS.set(callers);
        }
    }
}

/// The line key and line height a window's root render shares while it runs
/// ([`LineKey::frame`]).
pub struct FrameLine(Option<(gpui::WindowId, LineKey, DefiniteLength)>);

impl Drop for FrameLine {
    fn drop(&mut self) {
        FRAME_LINE.set(self.0.take());
    }
}

/// One text's laid-out width, with the text and what it was laid out with.
pub type TextWidth = RefCell<Option<(LineKey, String, Pixels)>>;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Lines [`line_widths`] / [`shaped_width`] asked the text system to lay out.
    pub static LINE_LAYOUTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times a [`PhraseLine`] on this thread built its phrases.
    pub static PREPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times a [`PhraseLine`] on this thread measured its runs.
    pub static MEASURED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Values measured for a few keys, the most recently used first, so the
/// windows, repository tabs, pages or text sizes drawn in turn each keep
/// theirs. A cache of one slot, keyed by what it measured, made two windows
/// measure their chrome again on each other's frames, every frame. It keeps
/// [`MEASURED_KEYS`], the least recently used giving way to a new key.
pub struct Measured<K, V>(Vec<(K, V)>);

/// How many keys a [`Measured`] keeps: more windows and text sizes than a
/// session draws in turn, few enough that a lookup stays a short scan.
const MEASURED_KEYS: usize = 8;

impl<K: PartialEq, V> Measured<K, V> {
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// What was measured for `key`, measured now with `measure` where it is
    /// not kept.
    pub fn get(&mut self, key: K, measure: impl FnOnce(&K) -> V) -> &V {
        let at = self.0.iter().position(|(kept, _)| *kept == key);
        self.kept(at, || {
            let value = measure(&key);
            (key, value)
        })
    }

    /// [`Self::get`] for the key `kept` finds, built by `key` only where it
    /// is not kept, so a lookup that finds an owned key allocates nothing.
    pub fn get_where(
        &mut self,
        kept: impl Fn(&K) -> bool,
        key: impl FnOnce() -> K,
        measure: impl FnOnce(&K) -> V,
    ) -> &V {
        let at = self.0.iter().position(|(held, _)| kept(held));
        self.kept(at, || {
            let key = key();
            let value = measure(&key);
            (key, value)
        })
    }

    /// The value kept `at`, moved to the front, or else the one `measured`
    /// makes, in front of the rest.
    fn kept(&mut self, at: Option<usize>, measured: impl FnOnce() -> (K, V)) -> &V {
        match at {
            Some(at) => self.0[..=at].rotate_right(1),
            None => {
                let entry = measured();
                self.0.truncate(MEASURED_KEYS - 1);
                self.0.insert(0, entry);
            }
        }
        &self.0[0].1
    }
}

impl<K: PartialEq, V> Default for Measured<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

/// `width` for `key`, computed again only when `key` changes, so a steady
/// render asks the text system nothing. `T` is one width or several taken
/// together.
pub fn cached_width<T: Copy>(
    cache: &'static std::thread::LocalKey<RefCell<Option<(LineKey, T)>>>,
    key: &LineKey,
    width: impl FnOnce() -> T,
) -> T {
    cache.with(|cache| {
        let mut cache = cache.borrow_mut();
        match &*cache {
            Some((cached, width)) if cached == key => *width,
            _ => {
                let width = width();
                *cache = Some((key.clone(), width));
                width
            }
        }
    })
}

/// `width` of `text` for the current font and sizes, computed again only when
/// either changes.
pub fn cached_text_width(
    cache: &'static std::thread::LocalKey<TextWidth>,
    text: &str,
    window: &Window,
    width: impl FnOnce() -> Pixels,
) -> Pixels {
    cached_text_width_for(cache, text, &LineKey::current(window), width)
}

/// `width` of `text` for the font and sizes `key` was read with, computed
/// again only when either changes.
pub fn cached_text_width_for(
    cache: &'static std::thread::LocalKey<TextWidth>,
    text: &str,
    key: &LineKey,
    width: impl FnOnce() -> Pixels,
) -> Pixels {
    cache.with(|cache| {
        let mut cache = cache.borrow_mut();
        match &*cache {
            Some((cached, cached_text, width)) if cached == key && cached_text == text => *width,
            _ => {
                let width = width();
                *cache = Some((key.clone(), text.to_owned(), width));
                width
            }
        }
    })
}

/// The widths `texts` take as single lines in the inherited interface font,
/// summed: each shaped by the text system, kerning and fallback fonts
/// included, and rounded up to a whole pixel as a text element sizes it.
pub fn line_widths(texts: &[(&str, Pixels)], window: &Window) -> Pixels {
    let weight = window.text_style().font_weight;
    texts
        .iter()
        .map(|(text, size)| shaped_width(text, *size, weight, window).ceil())
        .sum()
}

/// The width layout gives a line of text whose shaped width is `width`: its
/// text element rounds it up to a whole pixel, and layout rounds that up to
/// a whole device pixel (GPUI's `ceil_to_device_pixel`). At a whole scale
/// factor the two agree; at a fractional one, as at 1.5, the whole pixel
/// alone falls up to a device pixel short of what is drawn, so a form chosen
/// for a room it measured would not fit it.
pub fn laid_out_text_width(width: Pixels, window: &Window) -> Pixels {
    let scale = window.scale_factor();
    px((f32::from(width.ceil()) * scale).ceil() / scale)
}

/// One line of `text` as [`line_widths`] lays it out, at `weight`, unrounded.
pub fn shaped_width(text: &str, size: Pixels, weight: FontWeight, window: &Window) -> Pixels {
    let mut style = window.text_style();
    style.font_weight = weight;
    #[cfg(any(test, feature = "test-support"))]
    LINE_LAYOUTS.with(|count| count.set(count.get() + 1));
    window
        .text_system()
        .layout_line(text, size, &[style.to_run(text.len())], None)
        .width
}

/// One " · "-separated phrase of a line of phrases ([`phrase_runs`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Phrase {
    /// The phrase's words in the runs a line never breaks inside ([`PhraseLine`]): each key
    /// name is one run, "Page Up" with its space included; a "/" between two keys ends the
    /// run before it; and the separator ("·") ends the phrase's last run, so no line starts
    /// with either. GPUI's line wrapper breaks before `+`, `/`, `↑` and `·` wherever they
    /// stand, so inside one wrapping text "Shift+↑" could end a line at "Shift" and the
    /// separator could start one alone.
    pub runs: Vec<SharedString>,
}

/// The " · "-separated phrases of `text`, for a line laid out by phrase: it breaks between
/// two phrases, and inside one only where that phrase alone is wider than the line, so no
/// word of a phrase is left alone on a line, and there only between its runs. An empty
/// phrase, as in " · b", "a ·  · b" or "a · ", draws nothing, and a separator ends only a
/// phrase another is drawn after, so no "·" stands alone, starts a line or ends the text.
pub fn phrase_runs(text: &str) -> Vec<Phrase> {
    let parts: Vec<&str> = text
        .split(" · ")
        .filter(|part| !part.trim_matches(' ').is_empty())
        .collect();
    let last = parts.len().saturating_sub(1);
    parts
        .into_iter()
        .enumerate()
        .map(|(index, part)| Phrase {
            runs: unbreakable_runs(part, index < last),
        })
        .collect()
}

/// The key names the toolkit spells with a space ("Page Up", "Page Down"), whose space a
/// phrase never breaks at ([`Phrase::runs`]).
static SPACED_KEY_NAMES: std::sync::LazyLock<[String; 2]> =
    std::sync::LazyLock::new(|| ["pageup", "pagedown"].map(shortcuts::key_label));

/// `phrase`'s words in the runs a line never breaks inside ([`Phrase::runs`]), the separator
/// ending the last of them where `separated`.
fn unbreakable_runs(phrase: &str, separated: bool) -> Vec<SharedString> {
    let held: Vec<std::ops::Range<usize>> = SPACED_KEY_NAMES
        .iter()
        .flat_map(|name| phrase.match_indices(name.as_str()))
        .map(|(at, name)| at..at + name.len())
        .collect();
    let breaks = phrase
        .match_indices(' ')
        .map(|(at, _)| at)
        .filter(|at| !held.iter().any(|name| name.contains(at)))
        .chain([phrase.len()]);
    let mut runs: Vec<String> = Vec::new();
    let mut start = 0;
    for end in breaks {
        let word = &phrase[start..end];
        start = end + 1;
        match runs.last_mut() {
            _ if word.is_empty() => {}
            Some(run) if word == "/" => run.push_str(" /"),
            _ => runs.push(word.to_owned()),
        }
    }
    if separated && let Some(run) = runs.last_mut() {
        run.push_str(" ·");
    }
    runs.into_iter().map(Into::into).collect()
}

/// A line of " · "-separated phrases laid out by phrase ([`phrase_runs`]), each run
/// ([`Phrase::runs`]) drawn as `{id}-{index}-{run}` and the runs spaced by a space's width in
/// the text's style, so on one line they read as the text does. The line flows as text does,
/// a line breaking only between two runs and its gap never ending one (a separator's
/// trailing space, laid out as text, ran past the line's end and wrapped the "·" before it
/// onto a line of its own): a phrase that does not fit the rest of its line starts the next
/// line whole, and a phrase wider than the whole line starts where the line has room and
/// breaks between its runs, the next phrase following on its last line ([`Flow`]). Laid out
/// as one wrapping block per phrase, the phrase after a wrapped one started a line of its
/// own, which took Keyboard Shortcuts' help at 18 pt in a 461 × 490 window to five lines, one
/// past its dialog's clip.
pub struct PhraseLine {
    id: &'static str,
    text: SharedString,
}

impl PhraseLine {
    pub fn new(id: &'static str, text: impl Into<SharedString>) -> Self {
        Self {
            id,
            text: text.into(),
        }
    }
}

/// A [`PhraseLine`]'s phrases with the width of its gap and of each of its runs, measured in
/// the text style it is drawn in. The line keeps them in the frames that draw it, and gives
/// them up with the first that does not ([`PreparedPhrases::prepare`]).
pub struct PreparedPhrases {
    /// The text the phrases are of.
    text: SharedString,
    /// The font and size the widths were measured in.
    font: Font,
    size: Pixels,
    pub phrases: Vec<Phrase>,
    gap: Pixels,
    /// Each phrase's runs' widths, in the order of [`Phrase::runs`].
    widths: Vec<Vec<Pixels>>,
    /// The width the layout last measured the line at, with `None` for no limit, until the
    /// line's prepaint flows at it. GPUI snaps a box on both edges, so the box's own width
    /// can be nearly a device pixel from the width measured, and a line whose extent lay in
    /// between would draw another number of lines than it was given room for.
    measured: std::cell::Cell<Option<Option<Pixels>>>,
}

/// How many lines a [`PhraseLine`] of `text` takes `room` wide, at `size` in the window's
/// text style.
pub fn phrase_line_count(text: &str, size: Pixels, room: Pixels, window: &Window) -> usize {
    let mut style = window.text_style();
    style.font_size = size.into();
    let text = SharedString::from(text.to_owned());
    PreparedPhrases::prepare(None, &text, &style, window)
        .flow(Some(room), |_, _| {})
        .lines
}

/// How many lines of a given width a [`PhraseLine`]'s runs take ([`PreparedPhrases::flow`]).
pub struct Flow {
    pub lines: usize,
    /// The widest line's width.
    pub width: Pixels,
}

impl PreparedPhrases {
    /// `kept`, what the line kept from the frame before, where it holds `text` measured in
    /// `style`; otherwise `text` measured in `style`, from the phrases `kept` holds where only
    /// the style changed. Built and measured in every frame, the line built its phrases and
    /// shaped each of its runs again whenever its panel or dialog drew.
    pub fn prepare(
        kept: Option<std::rc::Rc<Self>>,
        text: &SharedString,
        style: &TextStyle,
        window: &Window,
    ) -> std::rc::Rc<Self> {
        let font = style.font();
        let size = style.font_size.to_pixels(window.rem_size());
        let phrases = match kept {
            Some(kept) if kept.text == *text && kept.font == font && kept.size == size => {
                return kept;
            }
            Some(kept) if kept.text == *text => kept.phrases.clone(),
            _ => {
                #[cfg(any(test, feature = "test-support"))]
                PREPARED.with(|count| count.set(count.get() + 1));
                phrase_runs(text)
            }
        };
        #[cfg(any(test, feature = "test-support"))]
        MEASURED.with(|count| count.set(count.get() + 1));
        let text_system = window.text_system();
        // Each run as wide as its text, which a text element would round up to a whole
        // pixel, and in 1/64 px, so a line sums its runs and gaps exactly in any order and
        // one laid out at its own width keeps them on one line.
        let width = |text: &str| {
            let width = text_system
                .layout_line(text, size, &[style.to_run(text.len())], None)
                .width;
            px((f32::from(width) * 64.).ceil() / 64.)
        };
        std::rc::Rc::new(Self {
            gap: width(" "),
            widths: phrases
                .iter()
                .map(|phrase| phrase.runs.iter().map(|run| width(run)).collect())
                .collect(),
            text: text.clone(),
            font,
            size,
            phrases,
            measured: Default::default(),
        })
    }

    /// The runs laid out in lines `width` wide, or on one line where `width` is `None`: each
    /// phrase on the line it starts on where the rest of that line holds it, else on the next
    /// line where a whole line does, and otherwise from where the line has room, its runs
    /// breaking where they must. `place` is told each run's line and its left edge on that
    /// line, phrase by phrase and run by run, so a frame's layout of a line keeps no list of
    /// them. Half a pixel of slack absorbs a layout rounding the line's width below the sum
    /// of its runs.
    pub fn flow(&self, width: Option<Pixels>, mut place: impl FnMut(usize, Pixels)) -> Flow {
        let fits = |extent: Pixels| width.is_none_or(|width| extent <= width + px(0.5));
        let mut flow = Flow {
            lines: 0,
            width: px(0.),
        };
        // The right edge of the line's last run, where the line holds any.
        let mut end: Option<Pixels> = None;
        for widths in &self.widths {
            let whole = widths.iter().copied().sum::<Pixels>()
                + self.gap * widths.len().saturating_sub(1) as f32;
            if let Some(at) = end
                && !fits(at + self.gap + whole)
                && fits(whole)
            {
                end = None;
            }
            for &run in widths {
                let mut left = end.map_or(px(0.), |at| at + self.gap);
                if end.is_some() && !fits(left + run) {
                    end = None;
                    left = px(0.);
                }
                if end.is_none() {
                    flow.lines += 1;
                }
                place(flow.lines - 1, left);
                end = Some(left + run);
                flow.width = flow.width.max(left + run);
            }
        }
        flow
    }
}

impl IntoElement for PhraseLine {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

/// What a [`PhraseLine`] lays out with: its prepared phrases, its line height, and its runs'
/// elements, laid out in its prepaint at the places its [`Flow`] gives them.
pub struct PhraseLineLayout {
    prepared: std::rc::Rc<PreparedPhrases>,
    line_height: Pixels,
    runs: Vec<AnyElement>,
}

impl Element for PhraseLine {
    type RequestLayoutState = PhraseLineLayout;
    /// In tests, a box over each phrase's runs, named `{id}-{index}`.
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.into())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        // In the style of the text this line is drawn in, which its parent sets.
        let style = window.text_style();
        // A line as tall as a text element draws one, snapped to the device's pixels, where
        // `line_height_in_pixels` rounds it to a whole pixel: 19 px, not 19.5, at 13 pt.
        let line_height = window.pixel_snap(
            style
                .line_height
                .to_pixels(style.font_size, window.rem_size()),
        );
        let prepared = window.with_element_state(
            global_id.expect("a phrase line has an id"),
            |kept, window| {
                let prepared = PreparedPhrases::prepare(kept, &self.text, &style, window);
                (prepared.clone(), prepared)
            },
        );
        let id = self.id;
        let mut runs = Vec::new();
        for (index, (phrase, widths)) in prepared.phrases.iter().zip(&prepared.widths).enumerate() {
            for (place, (run, &width)) in phrase.runs.iter().zip(widths).enumerate() {
                runs.push(
                    div()
                        .debug_selector(move || format!("{id}-{index}-{place}"))
                        .w(width)
                        .whitespace_nowrap()
                        .child(run.clone())
                        .into_any_element(),
                );
            }
        }
        let flowed = prepared.clone();
        let layout =
            window.request_measured_layout(Style::default(), move |known, available, _, _| {
                let width = known.width.or(match available.width {
                    AvailableSpace::Definite(width) => Some(width),
                    AvailableSpace::MinContent => Some(px(0.)),
                    AvailableSpace::MaxContent => None,
                });
                flowed.measured.set(Some(width));
                let flow = flowed.flow(width, |_, _| {});
                size(
                    known.width.unwrap_or(flow.width),
                    line_height * flow.lines as f32,
                )
            });
        (
            layout,
            PhraseLineLayout {
                prepared,
                line_height,
                runs,
            },
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let unbounded = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
        let at = |(line, left): (usize, Pixels)| {
            bounds.origin + point(left, layout.line_height * line as f32)
        };
        // At the width it was measured at, so it draws the lines it was given room for; the
        // box's own width where that measurement was not of this box.
        let device_pixel = px(1. / window.scale_factor());
        let width = layout
            .prepared
            .measured
            .take()
            .filter(|width| {
                width.is_none_or(|width| (width - bounds.size.width).abs() <= device_pixel)
            })
            .unwrap_or(Some(bounds.size.width));
        #[cfg(any(test, feature = "test-support"))]
        let mut places = Vec::new();
        let mut runs = layout.runs.iter_mut();
        layout.prepared.flow(width, |line, left| {
            #[cfg(any(test, feature = "test-support"))]
            places.push((line, left));
            if let Some(run) = runs.next() {
                run.prepaint_as_root(at((line, left)), unbounded, window, cx);
            }
        });
        #[cfg_attr(not(any(test, feature = "test-support")), expect(unused_mut))]
        let mut phrases = Vec::new();
        #[cfg(any(test, feature = "test-support"))]
        {
            let id = self.id;
            let mut places = places.into_iter();
            for (index, widths) in layout.prepared.widths.iter().enumerate() {
                let runs: Vec<_> = places.by_ref().take(widths.len()).zip(widths).collect();
                let (Some(&((first, _), _)), Some(&((last, _), _))) = (runs.first(), runs.last())
                else {
                    continue;
                };
                let left = runs
                    .iter()
                    .map(|&((_, left), _)| left)
                    .fold(bounds.size.width, Pixels::min);
                let right = runs
                    .iter()
                    .map(|&((_, left), width)| left + *width)
                    .fold(px(0.), Pixels::max);
                let mut phrase = div()
                    .debug_selector(move || format!("{id}-{index}"))
                    .w(right - left)
                    .h(layout.line_height * (last - first + 1) as f32)
                    .into_any_element();
                phrase.prepaint_as_root(at((first, left)), unbounded, window, cx);
                phrases.push(phrase);
            }
        }
        phrases
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        phrases: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        for element in layout.runs.iter_mut().chain(phrases) {
            element.paint(window, cx);
        }
    }
}

/// One fitted placeholder, cached by the text's font, scale, `rem` size and
/// the field's room so a frame at rest skips measuring.
pub type PlaceholderFit = RefCell<Option<(LineKey, Pixels, SharedString)>>;

/// `full`, or where it is wider than `room` at `size`, the most of it that
/// fits with an ellipsis, cut at a grapheme-cluster boundary after any spaces
/// and ellipsis it ends with; empty where not even its first cluster does, so
/// no lone ellipsis shows.
fn ellipsized(full: &str, room: Pixels, size: Pixels, window: &Window) -> SharedString {
    let weight = window.text_style().font_weight;
    cut_to_fit(full, |text| {
        shaped_width(text, size, weight, window) <= room
    })
}

/// [`ellipsized`]'s cut, with `fits` saying whether a text fits its room: a
/// longer text never fits where a shorter one does not, so a binary search
/// of the grapheme-cluster boundaries finds the longest cut that fits.
pub fn cut_to_fit(full: &str, fits: impl Fn(&str) -> bool) -> SharedString {
    use unicode_segmentation::UnicodeSegmentation as _;
    if fits(full) {
        return SharedString::from(full.to_owned());
    }
    let stem = gitturtle_theme::text_cut::trim_end_clusters(full, |c| c == '…');
    // The byte ends of `stem`'s first one, two, … grapheme clusters, short
    // of all, so a cut keeps a letter's marks, an emoji sequence or a flag.
    let ends: Vec<usize> = stem
        .grapheme_indices(true)
        .skip(1)
        .map(|(end, _)| end)
        .collect();
    let cut = |clusters: usize| {
        let kept = gitturtle_theme::text_cut::trim_end_clusters(
            &stem[..ends[clusters]],
            char::is_whitespace,
        );
        format!("{kept}…")
    };
    let (mut fitting, mut low, mut high) = (SharedString::default(), 0, ends.len());
    while low < high {
        let middle = (low + high) / 2;
        let text = cut(middle);
        if fits(&text) {
            fitting = text.into();
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    fitting
}

/// The first of `forms` that fits `room` whole at `size`, each a shorter
/// wording of the one before it in whole words; where none does, the last
/// as [`ellipsized`] fits it, so a word is cut only where even the shortest
/// form is too wide.
fn whole_form(forms: &[&str], room: Pixels, size: Pixels, window: &Window) -> SharedString {
    let weight = window.text_style().font_weight;
    let Some((shortest, wider)) = forms.split_last() else {
        return SharedString::default();
    };
    wider
        .iter()
        .find(|form| shaped_width(form, size, weight, window) <= room)
        .map_or_else(
            || ellipsized(shortest, room, size, window),
            |form| SharedString::from((*form).to_owned()),
        )
}

/// Fits `field`'s placeholder to the width the field lays its text out at:
/// the first of `forms`, its whole-word wordings from the longest, that
/// fits, else the shortest ending with an ellipsis rather than clipping a
/// glyph (`whole_form`). `text` is the size the field draws its text at, at
/// the default interface size: 12 pt for most fields, 11 pt for the
/// navigation's filter.
pub fn placeholder_fit<M: gpui_kit::base::input::InputModeKind + 'static>(
    field: Entity<gpui_kit::base::input::InputBaseState<M>>,
    cache: &'static std::thread::LocalKey<PlaceholderFit>,
    forms: &'static [&'static str],
    text: f32,
) -> impl IntoElement {
    FittedPlaceholder {
        field,
        cache,
        forms,
        text,
    }
}

/// What [`placeholder_fit`] returns: as it is laid out, it hands its field
/// the choice the field makes for its width as it is prepainted.
#[derive(IntoElement)]
struct FittedPlaceholder<M: gpui_kit::base::input::InputModeKind + 'static> {
    field: Entity<gpui_kit::base::input::InputBaseState<M>>,
    cache: &'static std::thread::LocalKey<PlaceholderFit>,
    forms: &'static [&'static str],
    text: f32,
}

impl<M: gpui_kit::base::input::InputModeKind + 'static> RenderOnce for FittedPlaceholder<M> {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            field,
            cache,
            forms,
            text,
        } = self;
        field.update(cx, |state, _| {
            state.set_placeholder_fit(Some(gpui_kit::base::input::PlaceholderFit {
                whole: forms.first().copied().unwrap_or_default().into(),
                fit: std::rc::Rc::new(move |room, window| {
                    fitted_placeholder(cache, forms, room, text, window)
                }),
            }));
        });
        div().absolute().size_0()
    }
}

/// `forms` at `text` pt as they fit `room` (`whole_form`), laid out again
/// only when the room, the font or the sizes change.
fn fitted_placeholder(
    cache: &'static std::thread::LocalKey<PlaceholderFit>,
    forms: &[&str],
    room: Pixels,
    text: f32,
    window: &Window,
) -> SharedString {
    let key = LineKey::current(window);
    cache.with(|cache| {
        let mut cache = cache.borrow_mut();
        match &*cache {
            Some((cached, width, text)) if *cached == key && *width == room => text.clone(),
            _ => {
                let fit = whole_form(forms, room, appearance::ui_text(text), window);
                *cache = Some((key, room, fit.clone()));
                fit
            }
        }
    })
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The client-decorated frame, its decorations and paddings, a test lays
    /// its window out in, for what is decided from the body's size
    /// ([`window_frame`]), as no test window has client decorations.
    pub static TEST_FRAME: std::cell::Cell<Option<(Decorations, Edges<Pixels>)>> =
        const { std::cell::Cell::new(None) };
    /// How many times this thread counted a text's lines as one wrapping text.
    pub static WRAPPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The window's decorations and the toolkit's `window_paddings` for them,
/// which inset the window's body. A test window has only the platform's own
/// decorations, so a test that lays its window out in a copy of the
/// client-decorated frame sets that frame here ([`TEST_FRAME`]).
pub fn window_frame(window: &Window) -> (Decorations, Edges<Pixels>) {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(frame) = TEST_FRAME.with(std::cell::Cell::get) {
        return frame;
    }
    (
        window.window_decorations(),
        gpui_kit::component::window_paddings(window),
    )
}

/// The size of the window's body as it is laid out
/// ([`laid_out_size`]). The header, the tab strip and the status bar span
/// this width; overlays fit inside this box.
pub fn body_size(window: &Window) -> Size<Pixels> {
    body_bounds(window).size
}

/// Where the window's body is laid out in this window ([`laid_out_bounds`]):
/// its origin and its size.
pub fn body_bounds(window: &Window) -> Bounds<Pixels> {
    let (decorations, paddings) = window_frame(window);
    laid_out_bounds(
        window.viewport_size(),
        window.scale_factor(),
        decorations,
        paddings,
    )
}

/// The size the window's content is laid out at, as the layout rounds it:
/// on each axis the viewport, less, inside a client-decorated frame, the
/// toolkit's `window_paddings` and its 1 px border on each untiled side,
/// each rounded to device pixels as the layout rounds it (a padding to the
/// nearest, the border as a stroke, never under one), and the far edge at
/// the device pixel it is snapped to. At scale factor 1.5 an untiled
/// frame's 20 px padding is 30 device pixels and its border 1, not 1.5, so
/// in a 1,061 px window the body is laid out 1,529 device pixels wide where
/// the window less the insets unrounded, snapped, would be 1,528.
pub fn laid_out_size(
    viewport: Size<Pixels>,
    scale: f32,
    decorations: Decorations,
    paddings: Edges<Pixels>,
) -> Size<Pixels> {
    laid_out_bounds(viewport, scale, decorations, paddings).size
}

/// Where the window's content is laid out, as the layout rounds it: its
/// near edges at the frame's insets, each a whole number of device pixels,
/// and its size as [`laid_out_size`] gives it. At scale factor 1.5 an
/// untiled frame's foot is 31 device pixels, so in a 980 px tall window the
/// content ends at 959⅓ px, where the window less the frame's 21 px
/// unrounded ends at 959.
pub fn laid_out_bounds(
    viewport: Size<Pixels>,
    scale: f32,
    decorations: Decorations,
    paddings: Edges<Pixels>,
) -> Bounds<Pixels> {
    // To the nearest device pixel, halves toward zero, as the layout rounds.
    let device = |length: f32| (length.abs() - 0.5).ceil().copysign(length);
    // Each side's inset in device pixels: inside a client-decorated frame,
    // its padding and, unless the frame is tiled against that side, its
    // border.
    let insets = match decorations {
        Decorations::Server => Edges::default(),
        Decorations::Client { tiling } => {
            let inset = |padding: Pixels, tiled: bool| {
                let border = if tiled { 0. } else { device(scale).max(1.) };
                device(f32::from(padding) * scale) + border
            };
            Edges {
                top: inset(paddings.top, tiling.top),
                right: inset(paddings.right, tiling.right),
                bottom: inset(paddings.bottom, tiling.bottom),
                left: inset(paddings.left, tiling.left),
            }
        }
    };
    // Each inset is a whole number of device pixels, so the content's near
    // edge lies on one, and its far edge is snapped where the layout snaps
    // it.
    let length = |viewport: Pixels, near: f32, far: f32| {
        let far = device(f32::from(viewport) * scale - far);
        px((far - near).max(0.) / scale)
    };
    Bounds::new(
        point(px(insets.left / scale), px(insets.top / scale)),
        size(
            length(viewport.width, insets.left, insets.right),
            length(viewport.height, insets.top, insets.bottom),
        ),
    )
}

pub const STATUS_BAR_HEIGHT: f32 = 26.;

/// The status bar's top edge in `window`, as the layout snaps it: the
/// window body's bottom edge in `window` rounded to whole device pixels as
/// the layout rounds it (`body_bounds`), less the bar, snapped to a whole
/// device pixel, so overlays placed above it sit cleanly on its border.
pub fn status_bar_top(window: &Window) -> Pixels {
    window.pixel_snap(
        body_bounds(window).bottom() - window.pixel_snap(appearance::ui_size(STATUS_BAR_HEIGHT)),
    )
}

/// The lines `text` wraps to at `size` in `room`, as its text element lays
/// it out in the inherited interface font. The text system takes `text` as
/// it comes: a shared or static text is handed over without a copy.
pub fn wrapped_lines(
    text: impl Into<SharedString>,
    size: Pixels,
    room: Pixels,
    window: &Window,
) -> usize {
    #[cfg(any(test, feature = "test-support"))]
    WRAPPED.with(|count| count.set(count.get() + 1));
    let text = text.into();
    let style = window.text_style();
    let run = style.to_run(text.len());
    window
        .text_system()
        .shape_text(text, size, &[run], Some(room), None)
        .map_or(usize::MAX, |lines| {
            lines
                .iter()
                .map(|line| line.wrap_boundaries().len() + 1)
                .sum()
        })
}

/// What introduces the service's own error in a failure.
pub const DETAIL: &str = "\nDetails: ";

/// Where a failure's quoted service error starts: the line after the
/// guidance. Any other message has none.
pub fn detail_start(message: &str) -> Option<usize> {
    message.find(DETAIL).map(|line_break| line_break + 1)
}

/// `message` as one text in its element's color, except a failure's quoted
/// service error, which is `muted`: secondary to the guidance above it. One
/// text keeps a line clamp and the accessible name on the whole message.
pub fn styled_message(message: &str, muted: u32) -> StyledText {
    let color = Some(rgb(muted).into());
    StyledText::new(message.to_owned()).with_highlights(detail_start(message).map(|start| {
        let style = HighlightStyle {
            color,
            ..Default::default()
        };
        (start..message.len(), style)
    }))
}

/// The first line of a multi-line answer that says anything; `None` where no
/// line does.
pub fn first_line(answer: &str) -> Option<&str> {
    answer.lines().map(str::trim).find(|line| !line.is_empty())
}

/// The code editor's line height, as a multiple of its text size (the
/// kit's `EDITOR_LINE_HEIGHT`), which GPUI rounds to a whole pixel.
const COMPARE_CODE_LINE_HEIGHT: f32 = 1.5;

/// The code editor's padding above and below its lines, which no line is
/// drawn in (the kit's medium field's `input_py`, at every text size), and
/// which layout draws on its whole device pixel, halves toward zero.
const COMPARE_CODE_PADDING: Pixels = px(8.);

/// The fewest whole rows of Split's text Compare's footer leaves in view
/// beneath an open Find bar before it gives way.
const SPLIT_FIND_ROWS: f32 = 3.;

/// The shrink factor of a failing Git LFS side's line, which gives up its
/// height before Split's room beside it, whose factor is 1.
pub const GIVES_FIRST: f32 = 1e6;

/// The height of [`SPLIT_FIND_ROWS`] whole rows of the comparison's text and
/// its padding: what a comparison keeps beneath a line above it that gives
/// way first, as a failing Git LFS side's does.
pub fn comparison_rows_floor(window: &Window) -> Pixels {
    comparison_floor(SPLIT_FIND_ROWS, window)
}

/// The height of `rows` whole rows of the comparison's text and its padding.
pub fn comparison_floor(rows: f32, window: &Window) -> Pixels {
    let line = (appearance::code_text() * COMPARE_CODE_LINE_HEIGHT).round();
    line * rows + window.pixel_snap(COMPARE_CODE_PADDING) * 2.
}

/// Compare's footer beneath the preview and its whole line.
pub struct CompareFooter {
    pub element: AnyElement,
    /// What the footer says, whole, which an image comparison keeps in its
    /// accessible description once the footer has given way.
    pub line: SharedString,
}

/// The footer's height before scaling, its top rule included.
pub const COMPARE_FOOTER_HEIGHT: f32 = 24.;
