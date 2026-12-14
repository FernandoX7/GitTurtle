//! Confirmation of explicit copy actions, and of the other actions that
//! confirm on the control they came from ([`confirm`]).

#[cfg(any(test, feature = "test-support"))]
use crate::a11y::written;
use crate::a11y::{LiveRegion as _, hidden_from_assistive_technology};
use crate::appearance::{self, palette};
#[cfg(any(test, feature = "test-support"))]
use crate::controls::note_control_icon;
use crate::controls::{
    EDGE_LABEL_LINE, EDGE_LABEL_PADDING, LABEL_TEXT, button_frame, control_icon, icon,
};
use gpui_kit::{
    component::{Icon, button::Button, tooltip::Tooltip},
    prelude::FluentBuilder,
    *,
};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    time::Duration,
};

/// How long a copy button reads "Copied".
pub const RESTORE_AFTER: Duration = Duration::from_millis(1500);
/// What a copied button reads, after its check icon.
pub const COPIED: &str = "Copied";

/// An action whose button confirms it in place ([`feedback_button`]): the
/// icon the button leads with at rest, the word it reads after the check
/// once [`confirm`] marks it, and the name tests find that state by
/// (`<id>/rest`, `<id>/<state>`).
#[derive(Clone, Copy, Debug)]
pub struct Action {
    pub icon: &'static str,
    pub done: &'static str,
    pub state: &'static str,
}

/// A copy: the copy icon, then Copied.
pub const COPY: Action = Action {
    icon: "copy",
    done: COPIED,
    state: "copied",
};

/// A copy of a hash, a commit's or an object's ID: the hash glyph, then
/// Copied.
pub const COPY_HASH: Action = Action {
    icon: "hash",
    done: COPIED,
    state: "copied",
};

#[derive(Default)]
struct Feedback {
    /// Counts confirmations; each one is a fresh announcement node.
    generation: usize,
    latest: Option<Confirmed>,
    /// Restores `latest`; replacing it cancels the previous one's timer.
    restore: Option<Task<()>>,
    /// The latest polite announcement without a confirmation ([`announce`]),
    /// which leaves `latest`'s mark and its timer alone.
    polite: Said,
    /// The latest alert ([`alert`]), which leaves both alone too.
    assertive: Said,
}
impl Global for Feedback {}

/// An announcement without a confirmation and the timer that ends it;
/// replacing it cancels the previous one's timer.
#[derive(Default)]
struct Said {
    latest: Option<Confirmed>,
    end: Option<Task<()>>,
}

impl Feedback {
    /// The announcements said politely, or at once if `assertive`.
    fn said(&mut self, assertive: bool) -> &mut Said {
        if assertive {
            &mut self.assertive
        } else {
            &mut self.polite
        }
    }
}

struct Confirmed {
    generation: usize,
    window: AnyWindowHandle,
    mark: Option<Mark>,
    announcement: SharedString,
    show_toast: bool,
}

/// A copy button and what it copies, which its Copied mark belongs to. The
/// button draws with it ([`copy_button`]) and its click copies with it
/// ([`copy`]), so the two cannot disagree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    control: ElementId,
    /// A hash of the content's identity, such as a commit id, or a byte path
    /// and its side, so the mark holds no copy of the content.
    subject: u64,
}

impl Mark {
    /// The mark of the copy button `control` while it copies the content
    /// `subject` identifies.
    pub fn new(control: impl Into<ElementId>, subject: impl Hash) -> Self {
        let mut hasher = DefaultHasher::new();
        subject.hash(&mut hasher);
        Self {
            control: control.into(),
            subject: hasher.finish(),
        }
    }

    /// The mark of one of several `name` controls in a list, one per `subject`.
    pub fn per_subject(name: &'static str, subject: impl Hash) -> Self {
        let mut hasher = DefaultHasher::new();
        subject.hash(&mut hasher);
        let subject = hasher.finish();
        Self {
            control: ElementId::NamedInteger(name.into(), subject),
            subject,
        }
    }

    /// The id of the button this mark belongs to.
    pub fn control(&self) -> &ElementId {
        &self.control
    }
}

/// Puts `text` on the clipboard and confirms it: `mark`, the copy button that
/// asked and what it copied (`None` for a keyboard copy without a button),
/// reads Copied, and assistive technology hears "Copied `what`".
pub fn copy(window: &mut Window, cx: &mut App, mark: Option<Mark>, what: &str, text: String) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    let show_toast = mark.is_none();
    confirm_inner(window, cx, mark, format!("{COPIED} {what}"), show_toast);
}

/// Confirms an action where it happened: `mark`, the button that asked and
/// what it acted on, reads its [`Action`]'s word for [`RESTORE_AFTER`], and
/// assistive technology hears `announcement` once, politely.
pub fn confirm(
    window: &mut Window,
    cx: &mut App,
    mark: Option<Mark>,
    announcement: impl Into<SharedString>,
) {
    confirm_inner(window, cx, mark, announcement, false);
}

fn confirm_inner(
    window: &mut Window,
    cx: &mut App,
    mark: Option<Mark>,
    announcement: impl Into<SharedString>,
    show_toast: bool,
) {
    let feedback = cx.default_global::<Feedback>();
    feedback.generation = feedback.generation.wrapping_add(1);
    let generation = feedback.generation;
    feedback.latest = Some(Confirmed {
        generation,
        window: window.window_handle(),
        mark,
        announcement: announcement.into(),
        show_toast,
    });
    // The whole window redraws, so a button inside a dialog or a child view
    // reads its confirmation without its owner being notified.
    window.refresh();
    let restore = cx.spawn(async move |cx| {
        cx.background_executor().timer(RESTORE_AFTER).await;
        cx.update(|cx| restore(generation, cx));
    });
    cx.global_mut::<Feedback>().restore = Some(restore);
}

/// Ends confirmation `generation`'s mark and announcement unless a newer one
/// replaced it, redrawing the window it was made in.
fn restore(generation: usize, cx: &mut App) {
    let feedback = cx.global_mut::<Feedback>();
    if feedback
        .latest
        .as_ref()
        .is_none_or(|latest| latest.generation != generation)
    {
        return;
    }
    if let Some(confirmed) = feedback.latest.take() {
        // The window may have closed since.
        let _ = confirmed.window.update(cx, |_, window, _| window.refresh());
    }
}

/// Announces `announcement` once, politely, from the window's announcement
/// node, as [`confirm`] does, without confirming on any control.
pub fn announce(window: &mut Window, cx: &mut App, announcement: impl Into<SharedString>) {
    say(window, cx, false, announcement.into());
}

/// Announces `alert` once, at once, from the window's alert node, which
/// leaves both a confirmation and a polite [`announce`] alone.
pub fn alert(window: &mut Window, cx: &mut App, alert: impl Into<SharedString>) -> Alerted {
    Alerted(say(window, cx, true, alert.into()))
}

/// An [`alert`] the window's alert node says, by its generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alerted(usize);

/// Takes back `alerted` unless a newer alert has replaced it or it has
/// ended.
pub fn withdraw(alerted: Alerted, cx: &mut App) {
    quiet(true, alerted.0, cx);
}

/// Says `announcement` from the window's alert node if `assertive`, and
/// otherwise from its announcement node, returning its generation.
fn say(window: &mut Window, cx: &mut App, assertive: bool, announcement: SharedString) -> usize {
    let feedback = cx.default_global::<Feedback>();
    feedback.generation = feedback.generation.wrapping_add(1);
    let generation = feedback.generation;
    feedback.said(assertive).latest = Some(Confirmed {
        generation,
        window: window.window_handle(),
        mark: None,
        announcement,
        show_toast: false,
    });
    window.refresh();
    let end = cx.spawn(async move |cx| {
        cx.background_executor().timer(RESTORE_AFTER).await;
        cx.update(|cx| quiet(assertive, generation, cx));
    });
    cx.global_mut::<Feedback>().said(assertive).end = Some(end);
    generation
}

/// Ends announcement `generation`, said at once if `assertive`, unless a
/// newer one replaced it or it has ended, redrawing the window it was made
/// in.
fn quiet(assertive: bool, generation: usize, cx: &mut App) {
    let said = cx.global_mut::<Feedback>().said(assertive);
    if said
        .latest
        .as_ref()
        .is_none_or(|said| said.generation != generation)
    {
        return;
    }
    if let Some(said) = said.latest.take() {
        // The window may have closed since.
        let _ = said.window.update(cx, |_, window, _| window.refresh());
    }
}

/// Whether `mark`'s control reads its confirmation now.
pub fn confirmed(mark: &Mark, cx: &App) -> bool {
    cx.try_global::<Feedback>()
        .and_then(|feedback| feedback.latest.as_ref())
        .is_some_and(|latest| latest.mark.as_ref() == Some(mark))
}

/// Subtle sighted confirmation pill for copy actions triggered without an
/// in-place button mark (such as keyboard shortcuts and context menus).
/// Automatically clears after [`RESTORE_AFTER`] and uses no motion.
pub fn visual_toast(window: &Window, cx: &App) -> Option<AnyElement> {
    let feedback = cx.try_global::<Feedback>()?;
    let latest = feedback.latest.as_ref()?;
    if latest.window != window.window_handle() || !latest.show_toast {
        return None;
    }
    let p = palette(cx);
    let text = latest.announcement.clone();
    Some(
        hidden_from_assistive_technology(
            div()
                .debug_selector(|| "copy-feedback-toast".into())
                .absolute()
                .right_4()
                .bottom_10()
                .px_3()
                .py_1p5()
                .rounded(px(7.))
                .bg(rgb(p.raised()))
                .border_1()
                .border_color(rgb(p.raised_edge()))
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(appearance::ui_text(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p.text))
                .child(icon("check", 14., p.accent))
                .child(text),
            true,
        )
        .into_any_element(),
    )
}

/// A copy button with the shared `button` frame and `mark`'s control id.
pub fn copy_button(
    mark: Mark,
    label: impl Into<SharedString>,
    tooltip: impl Into<SharedString>,
    cx: &App,
) -> Button {
    feedback_button(mark, COPY, label, tooltip, cx)
}

/// [`copy_button`] for a hash, a commit's or an object's ID, which leads
/// with the hash glyph rather than the copy icon ([`COPY_HASH`]).
pub fn copy_hash_button(
    mark: Mark,
    label: impl Into<SharedString>,
    tooltip: impl Into<SharedString>,
    cx: &App,
) -> Button {
    feedback_button(mark, COPY_HASH, label, tooltip, cx)
}

/// [`copy_hash_button`] as a ghost Button standing at a dialog's text edge in
/// a row pulled before it ([`crate::controls::edge_row`]).
pub fn edge_copy_hash_button(mark: Mark, label: impl Into<SharedString>, cx: &App) -> Button {
    let label = label.into();
    let frame = button_frame(mark.control.clone(), &label, COPY_HASH.icon, false)
        .h_auto()
        .min_h(appearance::ui_size(28.))
        .py(appearance::ui_size(EDGE_LABEL_PADDING))
        .flex_shrink(1.);
    confirming_with(
        frame,
        appearance::ui_size(6.),
        Fit::Reserve,
        mark,
        COPY_HASH,
        label,
        None,
        Lines::Wrap,
        cx,
    )
}

/// A button that confirms `action` in place as [`copy_button`] confirms a
/// copy.
pub fn feedback_button(
    mark: Mark,
    action: Action,
    label: impl Into<SharedString>,
    tooltip: impl Into<SharedString>,
    cx: &App,
) -> Button {
    let label = label.into();
    let frame = button_frame(mark.control.clone(), &label, action.icon, false);
    confirming_with(
        frame,
        appearance::ui_size(6.),
        Fit::Reserve,
        mark,
        action,
        label,
        Some(tooltip.into()),
        Lines::One,
        cx,
    )
}

/// [`feedback_button`] with no tooltip at all, not even its confirmation's
/// word.
pub fn still_feedback_button(
    mark: Mark,
    action: Action,
    label: impl Into<SharedString>,
    cx: &App,
) -> Button {
    let label = label.into();
    let frame = button_frame(mark.control.clone(), &label, action.icon, false);
    confirming_with(
        frame,
        appearance::ui_size(6.),
        Fit::Reserve,
        mark,
        action,
        label,
        None,
        Lines::One,
        cx,
    )
}

/// How a labelled control draws its confirmation in its bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// The check in the icon's place, then the word where the label starts,
    /// as Copied: the control is as wide as the wider of its content and
    /// that, at rest too.
    Reserve,
    /// The word alone, from where the icon starts, within the content's own
    /// width, for a control whose width a layout depends on.
    Within,
}

/// [`feedback_button`]'s content, naming and tooltip in `frame`.
#[expect(clippy::too_many_arguments)]
pub fn confirming(
    frame: Button,
    gap: impl Into<DefiniteLength>,
    fit: Fit,
    mark: Mark,
    action: Action,
    label: impl Into<SharedString>,
    tooltip: impl Into<SharedString>,
    cx: &App,
) -> Button {
    confirming_with(
        frame,
        gap,
        fit,
        mark,
        action,
        label,
        Some(tooltip.into()),
        Lines::One,
        cx,
    )
}

/// How a labelled control lays out its label in its bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lines {
    /// On one line, ending in an ellipsis where its frame is too narrow.
    One,
    /// Wrapped onto lines that start where its first does.
    Wrap,
}

#[expect(clippy::too_many_arguments)]
fn confirming_with(
    frame: Button,
    gap: impl Into<DefiniteLength>,
    fit: Fit,
    mark: Mark,
    action: Action,
    label: impl Into<SharedString>,
    tooltip: Option<SharedString>,
    lines: Lines,
    cx: &App,
) -> Button {
    let copied = confirmed(&mark, cx);
    let id = mark.control.clone();
    // Only tests read the icon back; a render builds no path for it.
    #[cfg(any(test, feature = "test-support"))]
    note_control_icon(&id, &format!("icons/{}.svg", action.icon));
    let label = label.into();
    let labelled = !label.is_empty();
    let gap = gap.into();
    let selector = id.clone();
    let mut button = frame.debug_selector(move || selector.to_string());
    let cell = |icon: Option<Icon>, text: SharedString, shown: bool, state: &'static str| {
        let (probe, text_probe) = (id.clone(), id.clone());
        div()
            .row_start(1)
            .col_start(1)
            .flex()
            .justify_start()
            .when(!shown, |cell| cell.invisible())
            .child(
                div()
                    .debug_selector(move || format!("{probe}/{state}"))
                    .flex()
                    .gap(gap)
                    .map(|content| match lines {
                        Lines::One => content.items_center(),
                        Lines::Wrap => content.items_start().min_w_0(),
                    })
                    .children(icon.map(|icon| {
                        match lines {
                            Lines::One => icon.into_any_element(),
                            Lines::Wrap => div()
                                .debug_selector(|| format!("{id}/{state}/icon"))
                                .flex_shrink_0()
                                .child(icon)
                                .into_any_element(),
                        }
                    }))
                    .when(!text.is_empty(), |content| {
                        let key = format!("{text_probe}/{state}/text");
                        let probe = key.clone();
                        content.child(
                            div()
                                .debug_selector(move || key)
                                .min_w_0()
                                .map(|text| match lines {
                                    Lines::One => text
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .line_height(relative(1.)),
                                    Lines::Wrap => text
                                        .whitespace_normal()
                                        .line_height(relative(EDGE_LABEL_LINE))
                                        .mt((appearance::ui_size(16.)
                                            - appearance::ui_text(LABEL_TEXT) * EDGE_LABEL_LINE)
                                            / 2.),
                                })
                                .child(text)
                                .children(appearance::text_probe(move || probe)),
                        )
                    })
                    .map(|content| laid_out::noted(content, &id, state)),
            )
    };
    button = button.child(
        div()
            .grid()
            .grid_cols(1)
            .map(|cells| match lines {
                Lines::One => cells.items_center(),
                Lines::Wrap => cells.items_start().flex_grow(1.).min_w_0(),
            })
            .child(cell(
                Some(control_icon(action.icon)),
                label.clone(),
                !copied,
                "rest",
            ))
            .child(cell(
                (!labelled || fit == Fit::Reserve).then(|| control_icon("check")),
                if labelled {
                    action.done.into()
                } else {
                    "".into()
                },
                copied,
                action.state,
            )),
    );
    if labelled {
        button = button.accessibility_label(label);
        return match tooltip {
            Some(tooltip) if !tooltip.is_empty() => button.tooltip(tooltip),
            _ => button,
        };
    }
    let Some(tooltip) = tooltip else {
        return button;
    };
    if tooltip.is_empty() {
        return if copied {
            button.tooltip(action.done)
        } else {
            button
        };
    }
    button
        .tooltip_through_press()
        .tooltip_view(move |window, cx| {
            let (text, state) = if self::confirmed(&mark, cx) {
                (SharedString::from(action.done), action.state)
            } else {
                (tooltip.clone(), "rest")
            };
            let probe = id.clone();
            Tooltip::element(move |_, _| {
                let probe = probe.clone();
                div()
                    .debug_selector(move || format!("{probe}/tooltip/{state}"))
                    .child(text.clone())
            })
            .build(window, cx)
        })
}

/// The polite status node announcing the latest confirmation or
/// announcement in `window`, drawn once at the window root until it ends.
pub fn announcement(window: &Window, cx: &App) -> Option<Stateful<Div>> {
    let feedback = cx.try_global::<Feedback>()?;
    let latest = [feedback.latest.as_ref(), feedback.polite.latest.as_ref()]
        .into_iter()
        .flatten()
        .filter(|made| made.window == window.window_handle())
        .max_by_key(|made| made.generation)?;
    let node = div()
        .id(("copy-announcement", latest.generation))
        .debug_selector(|| "copy-announcement".into())
        .role(Role::Status)
        .polite()
        .aria_label(latest.announcement.clone())
        .aria_value(latest.announcement.clone())
        .absolute()
        .size(px(1.))
        .overflow_hidden();
    #[cfg(any(test, feature = "test-support"))]
    written::built(&node);
    Some(node)
}

/// The alert node announcing the latest [`alert`] in `window`, drawn once
/// at the window root beside [`announcement`]'s until it ends.
pub fn alert_announcement(window: &Window, cx: &App) -> Option<Stateful<Div>> {
    let alerted = cx
        .try_global::<Feedback>()?
        .assertive
        .latest
        .as_ref()
        .filter(|alerted| alerted.window == window.window_handle())?;
    let node = div()
        .id(("copy-alert", alerted.generation))
        .debug_selector(|| "copy-alert".into())
        .role(Role::Alert)
        .assertive()
        .aria_label(alerted.announcement.clone())
        .aria_value(alerted.announcement.clone())
        .absolute()
        .size(px(1.))
        .overflow_hidden();
    #[cfg(any(test, feature = "test-support"))]
    written::built(&node);
    Some(node)
}

/// What each of a feedback Button's contents takes as laid out, in tests.
pub mod laid_out {
    use super::*;
    #[cfg(any(test, feature = "test-support"))]
    use std::{cell::RefCell, collections::HashMap};

    #[cfg(any(test, feature = "test-support"))]
    thread_local! {
        static CONTENTS: RefCell<HashMap<(String, &'static str), Bounds<Pixels>>> =
            RefCell::default();
    }

    pub(super) fn noted(content: Div, id: &ElementId, state: &'static str) -> Div {
        #[cfg(any(test, feature = "test-support"))]
        {
            use gpui_kit::base::ElementExt as _;
            let id = id.to_string();
            content.on_prepaint(move |bounds, _, _| {
                CONTENTS.with(|contents| contents.borrow_mut().insert((id, state), bounds));
            })
        }
        #[cfg(not(any(test, feature = "test-support")))]
        {
            let _ = (id, state);
            content
        }
    }

    /// The bounds of each content control `id` laid out in its last frame,
    /// its icon included.
    #[cfg(any(test, feature = "test-support"))]
    pub fn contents(id: &str) -> Vec<Bounds<Pixels>> {
        CONTENTS.with(|contents| {
            contents
                .borrow()
                .iter()
                .filter(|((control, _), _)| control == id)
                .map(|(_, bounds)| *bounds)
                .collect()
        })
    }
}

/// Test probes for inspecting copy feedback, announcements, and alerts in
/// GPUI tests across UI crates.
#[cfg(any(test, feature = "test-support"))]
pub mod test_probes {
    use super::*;

    /// Which content a copy button draws.
    #[derive(Debug, PartialEq)]
    pub enum Shows {
        Rest,
        Copied,
    }

    /// What copy button `id` drew in the last frame: exactly one of its
    /// cells is painted.
    pub fn shows(cx: &mut VisualTestContext, id: &str) -> Shows {
        let mut drawn = |state| cx.debug_bounds(format!("{id}/{state}").leak());
        match (drawn("rest"), drawn("copied")) {
            (Some(_), None) => Shows::Rest,
            (None, Some(_)) => Shows::Copied,
            drawn => panic!("{id} drew {drawn:?}"),
        }
    }

    /// The copy announcement the last frame drew at the window root: its
    /// node's id and its name, which is also its value.
    pub fn announced(cx: &mut VisualTestContext) -> Option<(ElementId, String)> {
        cx.debug_bounds("copy-announcement")?;
        cx.update(|window, cx| {
            let node = announcement(window, cx).expect("the drawn copy is current");
            let mut a11y =
                gpui::accesskit::Node::new(node.a11y_role().expect("announcement has a11y role"));
            node.write_a11y_info(&mut a11y);
            assert_eq!(a11y.role(), Role::Status);
            assert_eq!(
                a11y.label(),
                a11y.value(),
                "AT-SPI reads the name, macOS the value"
            );
            Some((
                gpui::Element::id(&node).expect("announcement has element id"),
                a11y.label()?.to_owned(),
            ))
        })
    }

    /// The alert the last frame drew at the window root: its node's id and
    /// its name, which is also its value.
    pub fn alerted(cx: &mut VisualTestContext) -> Option<(ElementId, String)> {
        cx.debug_bounds("copy-alert")?;
        cx.update(|window, cx| {
            let node = alert_announcement(window, cx).expect("the drawn alert is current");
            let mut a11y =
                gpui::accesskit::Node::new(node.a11y_role().expect("alert has a11y role"));
            node.write_a11y_info(&mut a11y);
            assert_eq!(a11y.role(), Role::Alert);
            assert_eq!(
                a11y.label(),
                a11y.value(),
                "AT-SPI reads the name, macOS the value"
            );
            Some((
                gpui::Element::id(&node).expect("alert has element id"),
                a11y.label()?.to_owned(),
            ))
        })
    }

    pub fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"));
        cx.simulate_click(bounds.center(), Modifiers::default());
    }

    pub fn clipboard(cx: &mut VisualTestContext) -> String {
        cx.read(|cx| {
            cx.read_from_clipboard()
                .expect("clipboard item present")
                .text()
                .expect("clipboard item has text")
        })
    }

    /// Lets `time` pass and runs what it wakes. Only a window that asked for
    /// a frame draws one.
    pub fn wait(cx: &mut VisualTestContext, time: Duration) {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
    }
}
