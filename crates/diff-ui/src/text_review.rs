//! Bounded, presentation-only UI constants, captions, and options-bar
//! helpers for text review.

pub use gitturtle_diff_model::text_review::{CONTEXT_STEPS, Options, next_change};
use gitturtle_ui::{
    LineKey, TextWidth, appearance, cached_text_width, cached_width, counted, line_widths, refusing,
};
use gpui_kit::{
    InteractiveElement, Pixels, Window,
    component::{
        Sizable,
        button::{Button, ButtonVariants},
    },
    prelude::FluentBuilder,
};

/// The collapsed Options button's tooltip: the explanations of the options
/// it holds.
pub const OPTIONS_TOOLTIP: &str = "Hide whitespace-only changes, expand unchanged \
     context (3, 12, 48, then 192 lines) or reset to the original diff. Source tabs keep exact \
     content; partial staging requires the original diff.";

/// The caption while the review shows Git's own diff. Like the captions of
/// the review's other states, it says what the review shows, so where it
/// closes the Options menu below a separator it reads as state rather than
/// as the title of an empty group, as "Original Git diff" did.
pub const ORIGINAL_CAPTION: &str = "Showing the original Git diff";

/// The caption while the review's own read failed, as past its limits, and
/// its error replaces the diff: the content area shows no diff, original or
/// reviewed, so the caption says the review is unavailable; the body gives
/// the reason, and Reset review beside it brings the diff back.
pub const UNAVAILABLE_CAPTION: &str = "Review unavailable";

/// The review bar's caption for `options`, or for a read whose error
/// replaces the diff (`unavailable`), and whether it reads in the colour of
/// a modified review rather than muted: it names what the content area
/// shows.
pub fn review_caption(options: Options, unavailable: bool) -> (&'static str, bool) {
    if unavailable {
        (UNAVAILABLE_CAPTION, true)
    } else if options.hide_whitespace {
        ("Review filter active · exact source retained", true)
    } else if options != Options::default() {
        ("Expanded context · partial staging unavailable", true)
    } else {
        (ORIGINAL_CAPTION, false)
    }
}

/// One item of the collapsed review options' menu.
pub struct MenuItem {
    pub label: String,
    /// The accessible name, where it says more than the label: the full
    /// row's button's name.
    pub name: Option<String>,
    /// `Some` for an item that toggles, announced as a check menu item.
    pub checked: Option<bool>,
    pub disabled: bool,
    /// The options it chooses, from those current when it is chosen.
    pub choose: fn(Options) -> Option<Options>,
}

/// `options` with the next context step, or `None` at the last.
pub fn more_context(options: Options) -> Option<Options> {
    CONTEXT_STEPS
        .iter()
        .copied()
        .find(|&n| n > options.context)
        .map(|context| Options { context, ..options })
}

/// The context control's label, led by what it does and showing the context
/// each hunk has now, in the full row and the Options menu alike.
pub fn context_label(context: usize) -> String {
    format!("More context ({})", counted(context, "line", "lines"))
}

/// The context control's accessible name, its label in words, for the full
/// row's button and the Options menu's item alike.
pub fn context_name(context: usize) -> String {
    format!("More context, {} shown", counted(context, "line", "lines"))
}

/// The full row's context button. Its accessible name says what it does and
/// the context shown now, and its tooltip the step it takes. `busy` refuses
/// it, which it looks only where `looks_busy` (`refusing`).
pub fn context_button(options: Options, busy: bool, looks_busy: bool) -> Button {
    let context = options.context;
    let next = more_context(options);
    Button::new("expand-text-context")
        .debug_selector(|| "expand-text-context".into())
        .small()
        .ghost()
        .label(context_label(context))
        .accessibility_label(context_name(context))
        .map(|button| {
            refusing(
                button,
                || "expand-text-context".into(),
                busy || next.is_none(),
                looks_busy || next.is_none(),
            )
        })
        .tooltip(match next {
            Some(next) => format!(
                "Show {} unchanged lines around each hunk instead of {context}, in steps of 3, \
                 12, 48, then 192. Split and source tabs contain the full bounded preview.",
                next.context
            ),
            None => format!(
                "Each hunk shows {context} unchanged lines around it, the most this review \
                 shows. Split and source tabs contain the full bounded preview."
            ),
        })
}

/// The Options menu, as the full row's Hide whitespace, More context and
/// Reset review buttons: whitespace a checked item, context showing its value,
/// named as its button is and disabled at its last step, reset disabled as its
/// button is.
pub fn options_menu(options: Options, busy: bool, reset_disabled: bool) -> [MenuItem; 3] {
    [
        MenuItem {
            label: "Hide whitespace".into(),
            name: None,
            checked: Some(options.hide_whitespace),
            disabled: busy,
            choose: |options| {
                Some(Options {
                    hide_whitespace: !options.hide_whitespace,
                    ..options
                })
            },
        },
        MenuItem {
            label: context_label(options.context),
            name: Some(context_name(options.context)),
            checked: None,
            disabled: busy || more_context(options).is_none(),
            choose: more_context,
        },
        MenuItem {
            label: "Reset review".into(),
            name: None,
            checked: None,
            disabled: reset_disabled,
            choose: |_| Some(Options::default()),
        },
    ]
}

/// The width the review options take on one row as they first appear, with
/// [`ORIGINAL_CAPTION`]: `px_3` on either side, six items `gap_1` apart, and
/// five small buttons with `px_2` on either side of a `text_sm` label.
pub fn options_row_width(window: &Window) -> Pixels {
    let rem = window.rem_size();
    rem * (2. * 0.75 + 5. * 0.25 + 5. * 2. * 0.5)
        + cached_width(&OPTIONS_ROW, &LineKey::current(window), || {
            let label = rem * 0.875;
            let context = context_label(Options::default().context);
            line_widths(
                &[
                    ("Previous change", label),
                    ("Next change", label),
                    ("Hide whitespace", label),
                    (&context, label),
                    ("Reset review", label),
                    (ORIGINAL_CAPTION, appearance::ui_text(11.)),
                ],
                window,
            )
        })
}

/// The column the collapsed review options need to show `caption` whole
/// beside them.
pub fn collapsed_caption_width(caption: &str, window: &Window) -> Pixels {
    let rem = window.rem_size();
    (rem * (2. * 0.75 + 3. * 0.25 + 2. * 1.5 + 2. * 0.5 + 0.25 + 0.875)).ceil()
        + cached_text_width(&COLLAPSED_CAPTION, caption, window, || {
            line_widths(
                &[
                    ("Options", rem * 0.875),
                    (caption, appearance::ui_text(11.)),
                ],
                window,
            )
        })
}

thread_local! {
    /// The review options' laid-out labels, by font and size.
    pub static OPTIONS_ROW: std::cell::RefCell<Option<(LineKey, Pixels)>> =
        const { std::cell::RefCell::new(None) };
    /// The collapsed row's Options label and the caption it shows, laid out.
    static COLLAPSED_CAPTION: TextWidth = const { std::cell::RefCell::new(None) };
}
