//! Native GitHub collaboration bridge (`gitturtle-github-ui` + `GitTurtle` host).

use crate::native_accessibility::AppMenu as _;
use crate::native_accessibility::LiveRegion as _;
use crate::*;
use gitturtle_core::{HistoryCancellation, OperationControl, RevisionComparison};
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::prelude::FluentBuilder as _;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

pub use gitturtle_github_ui::{
    BoxedOperation, BoxedReply, GithubHost, INTERRUPTED, MarkdownPreparer, PreparedMarkdown,
    RequestKind, flush_all_github_drafts_non_destructive, open_panel_dialog, running_request,
};

#[cfg(test)]
pub use gitturtle_github_ui::{
    Confirmation, DraftIssue, Panel, WarmPanel, WarmPanels, conversations, phrases, request_labels,
    text_inset,
};

#[cfg(test)]
#[path = "github_view/review.rs"]
pub(crate) mod review;

#[cfg(test)]
use crate::github::{
    self, Action, Client, NewPull, PullRequest, Repository,
    conversations::CapturedThread,
    drafts::{self, Draft},
    review::{PullFile, UiTransport},
};
#[cfg(test)]
use gitturtle_github_ui::review::Section;
#[cfg(test)]
use std::time::Duration;
#[cfg(test)]
mod phrase_bench;
#[cfg(test)]
mod rest_bench;

struct AppPreparedMarkdown(Arc<crate::markdown_view::Comparison>);

impl PreparedMarkdown for AppPreparedMarkdown {
    fn into_view(self: Box<Self>, cx: &mut App) -> AnyView {
        cx.new(|cx| crate::markdown_view::View::new(self.0, true, cx))
            .into()
    }
}

fn prepare_inline_markdown(
    source: &str,
    dark: bool,
    check: &(dyn Fn() -> anyhow::Result<()> + Sync),
) -> Option<Box<dyn PreparedMarkdown>> {
    let theme = if dark {
        gitturtle_preview::mermaid::MermaidTheme::Dark
    } else {
        gitturtle_preview::mermaid::MermaidTheme::Light
    };
    crate::markdown_view::prepare_inline(source, theme, check)
        .map(|comparison| Box::new(AppPreparedMarkdown(comparison)) as Box<dyn PreparedMarkdown>)
}

#[derive(Clone)]
pub(crate) struct AppGithubHost {
    app: WeakEntity<GitTurtle>,
    operations: gitturtle_ui::operations::SerialExecutor,
    focus_ring: focus_ring::FocusRing,
    remote_name: Entity<gpui_kit::component::input::InputState>,
}

impl AppGithubHost {
    pub(crate) fn from_owner(owner: &GitTurtle, cx: &Context<GitTurtle>) -> Self {
        Self {
            app: cx.entity().downgrade(),
            operations: owner.operations.clone(),
            focus_ring: owner.focus_ring.clone(),
            remote_name: owner.remote_name.clone(),
        }
    }

    #[cfg(test)]
    pub(crate) fn new(app: &Entity<GitTurtle>, cx: &App) -> Self {
        let owner = app.read(cx);
        Self {
            app: app.downgrade(),
            operations: owner.operations.clone(),
            focus_ring: owner.focus_ring.clone(),
            remote_name: owner.remote_name.clone(),
        }
    }
}

impl GithubHost for AppGithubHost {
    fn host_entity_id(&self) -> Option<EntityId> {
        Some(self.app.entity_id())
    }

    fn operations(&self, _cx: &App) -> Option<gitturtle_ui::operations::SerialExecutor> {
        self.app.upgrade().map(|_| self.operations.clone())
    }

    fn preferences_writer(&self, cx: &App) -> Option<gitturtle_ui::operations::SerialExecutor> {
        self.app
            .upgrade()
            .map(|app| app.read(cx).preferences_writer.clone())
    }

    fn shared_preferences_writer(&self, cx: &mut App) -> gitturtle_ui::operations::SerialExecutor {
        crate::shared_preferences_writer(cx)
    }

    fn submit_github_request(
        &self,
        kind: RequestKind,
        repository: std::path::PathBuf,
        operation: BoxedOperation,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(OperationControl, BoxedReply), Option<&'static str>> {
        let Some(app) = self.app.upgrade() else {
            return Err(None);
        };
        app.update(cx, |this, cx| {
            this.submit_github_request(kind, repository, operation, window, cx)
                .map_err(Some)
        })
    }

    fn cancel_with_operation(&self, local: HistoryCancellation, cx: &mut App) {
        if let Some(app) = self.app.upgrade() {
            app.update(cx, |owner, _| owner.cancel_with_operation(local));
        }
    }

    fn focus_ring(&self, _cx: &App) -> Option<focus_ring::FocusRing> {
        self.app.upgrade().map(|_| self.focus_ring.clone())
    }

    fn modal_return(&self, window: &Window, cx: &mut App) -> Option<FocusHandle> {
        self.app
            .upgrade()
            .map(|app| app.update(cx, |owner, _| owner.modal_return(window)))
    }

    fn show_revision_comparison(
        &self,
        worktree: &Path,
        comparison: RevisionComparison,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(app) = self.app.upgrade() {
            app.update(cx, |owner, cx| {
                if owner.path.as_deref() == Some(worktree) && owner.page == AppPage::Repository {
                    owner.show_revision_comparison(comparison, window, cx);
                }
            });
        }
    }

    fn remote_name(&self, cx: &App) -> String {
        self.app
            .upgrade()
            .map(|_| self.remote_name.read(cx).value().trim().to_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "origin".to_owned())
    }

    fn checkout_pr_branch(
        &self,
        worktree: &Path,
        remote: String,
        number: u64,
        local_branch: String,
        expected_head_sha: String,
        expected_github_repo: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        app.update(cx, |this, cx| {
            if this.path.as_deref() != Some(worktree) {
                return;
            }
            this.write(
                gitturtle_core::WriteCommand::CheckoutPullRequest {
                    remote,
                    number,
                    local_branch,
                    expected_head_sha,
                    expected_github_repo,
                },
                "Fetching PR branch…",
                window,
                cx,
            );
        });
    }

    fn linux_plaintext_keyring_note_dismissed(&self, cx: &App) -> bool {
        self.app
            .upgrade()
            .is_some_and(|app| app.read(cx).settings.linux_plaintext_keyring_note_dismissed)
    }

    fn dismiss_linux_plaintext_keyring_note(&self, window: &mut Window, cx: &mut App) {
        if let Some(app) = self.app.upgrade() {
            app.update(cx, |app, cx| {
                app.settings.linux_plaintext_keyring_note_dismissed = true;
                app.save_preferences(window, cx);
            });
        }
    }

    fn markdown_preparer(&self) -> Option<MarkdownPreparer> {
        Some(prepare_inline_markdown)
    }

    fn menu_button(
        &self,
        trigger: Button,
        build: Rc<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static>,
    ) -> AnyElement {
        trigger
            .app_menu(move |menu, window, cx| build(menu, window, cx))
            .into_any_element()
    }

    #[cfg(target_os = "linux")]
    fn linux_window_identifier_future(
        &self,
    ) -> Option<futures::future::BoxFuture<'static, Option<ashpd::WindowIdentifier>>> {
        Some(gpui_linux::active_window_identifier())
    }
}

#[derive(Default)]
pub(crate) struct OpenRefusal {
    /// How many presses have been refused, so each is announced again with a fresh node.
    turns: usize,
    note: Option<OpenRefusalNote>,
    /// Where Pull requests was last laid out, full or compact, which a keyboard press's answer
    /// stands beside as its tooltip does ([`GitTurtle::github_refusal_announcement`]), read as
    /// the answer is prepainted, after the button in the same frame.
    button: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    /// Where the header's and the tab strip's other controls were prepainted in the frame being
    /// drawn, each where its clip leaves it shown, which the reason's popup at Pull requests
    /// stands clear of ([`pull_requests_answer_side`]): the return action, the repository
    /// identity, History and Changes, a running write's status and Cancel, Projects, the
    /// profile and Settings, each repository tab with its close button, Menu, Open repository
    /// tab and Workspaces ([`GitTurtle::header_control`]). Forgotten as each frame's tab strip,
    /// the first of those rows, is built ([`GitTurtle::begin_header_controls`]).
    controls: std::rc::Rc<std::cell::RefCell<Vec<Bounds<Pixels>>>>,
    /// [`Self::controls`] as the frame before recorded them, which decides ahead of their
    /// recording whether a frame lays out the reason's popup to choose its side
    /// ([`PlacedAnswer`]).
    last_controls: std::rc::Rc<std::cell::RefCell<Vec<Bounds<Pixels>>>>,
    /// The side of Pull requests the reason's popup took as it was last prepainted while the
    /// panel was refused, which the pointer's tooltip takes there ([`PlacedAnswer`]); none
    /// where nothing refuses the panel. The kit reads it as it places that tooltip, later in
    /// the same frame (`Button::tooltip_view_at`).
    side: std::rc::Rc<std::cell::Cell<Option<gpui_kit::base::Placement>>>,
    /// While the panel is refused and no keyboard press's answer is kept, the reason's popup,
    /// never drawn, laid out to choose the side the pointer's tooltip takes in a frame whose
    /// inputs to that side changed ([`AnswerSide`]); built once for each reason.
    measure: std::cell::RefCell<Option<KeptAnswer>>,
    /// The side the reason's popup last took, with what it was chosen from, kept for the
    /// window, so a frame that changes none of that lays out no popup to choose it again and
    /// asks for no frame more ([`PlacedAnswer`]).
    placed: std::rc::Rc<std::cell::RefCell<Option<AnswerSide>>>,
    /// Whether the last frame drawn already showed a keyboard press's answer at the button: a
    /// pointer hover that starts on Frame 2+ of an answer stays suppressed even after the write
    /// ends, without detaching the trigger's tooltip (which would drop `TooltipLifetime` and tear
    /// down a pointer resting since Frame 1).
    answered: std::rc::Rc<std::cell::Cell<bool>>,
    /// Whether the kit's tooltip overlay built the button's pointer tooltip in the last frame
    /// drawn as the empty view it builds for a request the button made while a keyboard press's
    /// answer stood: the overlay then held the button's own request, and no other control's,
    /// which the button's prepaint later in that frame hides unless the pointer rests on the
    /// button ([`GitTurtle::refusing_pull_requests`]). Cleared as the header is built in each
    /// frame, before the overlay builds, so it reflects the last frame drawn alone, and only
    /// that frame's prepaint reads it: the answer's end, between frames, reads none of it, so a
    /// neighbour's hover that took the overlay since is never hidden for a request it no
    /// longer holds.
    built_empty: std::rc::Rc<std::cell::Cell<bool>>,
    /// Whether the empty build came from a hover that started after the answer's first frame, so
    /// the button's prepaint hides the overlay even while the pointer rests on the button.
    built_suppressed: std::rc::Rc<std::cell::Cell<bool>>,
    /// The key of a keyboard press of Pull requests the panel refused as it went down, until
    /// it comes up: its repeats answer nothing more and its key-up presses nothing, also once
    /// the write has ended ([`GitTurtle::pull_requests_key_down`]). This latch is the
    /// button's own, not the kit's: a key-up lost while focus and the window's activation
    /// stay as they were, as X11 drops one within 20 ms of the next press, leaves it set, and
    /// that key's next press then opens nothing, which a second press does; it never makes a
    /// write. Focus leaving the button and the window turning inactive clear it.
    held: Option<&'static str>,
    /// For a press by Return or Space, the tooltip that answers it at the button, as the
    /// pointer's tooltip answers a click there, for as long as the button keeps focus and the
    /// panel stays refused ([`GitTurtle::answer_pull_requests_at_button`]).
    at_button: Option<KeptAnswer>,
    /// Takes the answer at the button, and the held press, away as focus leaves the button.
    _blur: Option<Subscription>,
    /// Builds the answer at the button again as the reason the panel is refused changes, and
    /// takes it away as what refused the panel ends.
    _spell: Option<Subscription>,
}
/// The answer a keyboard press of Pull requests stands at the button, and the reason it says.
struct KeptAnswer {
    reason: &'static str,
    view: AnyView,
}
struct OpenRefusalNote {
    turn: usize,
    /// The reason the press was refused for, which another reason refusing the panel, or none,
    /// drops the note for ([`GitTurtle::say_github_open_refused`]).
    cause: &'static str,
    /// What it says, in the words the button's tooltip gives ([`open_refused_sentence`]).
    reason: SharedString,
    _expiry: Task<()>,
    /// Drops the note as the panel's refusal changes from `cause`.
    _watch: Subscription,
}
/// The tooltip Pull requests gives, `text`, as the pointer's tooltip and a keyboard press's
/// answer draw it, its text drawn as `pull-requests/tooltip/‹text›` for tests.
fn pull_requests_tooltip(text: SharedString, cx: &mut App) -> AnyView {
    cx.new(|_| {
        Tooltip::element(move |_, _| {
            let probe = text.clone();
            div()
                .debug_selector(move || format!("pull-requests/tooltip/{probe}"))
                .child(text.clone())
        })
    })
    .into()
}
/// Whether the pointer rests on Pull requests, laid out at `bounds`: inside it, and the last
/// input the pointer's, since GPUI takes a key press as ending a hover until the pointer moves.
fn pointer_rests(window: &Window, bounds: Bounds<Pixels>) -> bool {
    !window.last_input_was_keyboard() && bounds.contains(&window.mouse_position())
}
/// The kit tooltip's margin around its popup inside the element its positioner places, in rems
/// (`POPUP_MARGIN` in the kit's `tooltip.rs`, private there): the popup's drawn edge, its 1 px
/// border, stands this far inside that element.
const TOOLTIP_POPUP_MARGIN: f32 = 0.75;
/// The side of Pull requests, laid out at `button`, on which the reason's popup, the element of
/// `size` the kit's tooltip positioner places beside the button as it places the pointer's
/// tooltip, centred on it and clamped into the window's 4 px margin, covers the least of the
/// other controls of the header and the tab strip, `controls`, and of the button itself: above
/// where its drawn edge covers none of them, else below where it covers none, else the side
/// where it covers less of them, by area. Its drawn edge stands the popup's margin inside the
/// element, and the button's focus ring's room clear of the ring above or below it. Placed
/// above wherever it fitted, at 13 pt in a 1,480 × 973 window the answer covered the tab strip
/// over the repository tabs, and in a 461 × 490 one the Changes tab too, so their names were
/// lost for the whole write.
fn pull_requests_answer_side(
    button: Bounds<Pixels>,
    controls: &[Bounds<Pixels>],
    size: Size<Pixels>,
    window: &Window,
) -> gpui_kit::base::Placement {
    use gpui_kit::base::Placement;
    let inset = window.rem_size() * TOOLTIP_POPUP_MARGIN;
    // The positioner's margin, outside the client inset of client-side decorations.
    let margin = px(4.) + window.client_inset().unwrap_or(px(0.));
    let viewport = window.viewport_size();
    let (right, foot) = (
        (viewport.width - margin).max(margin),
        (viewport.height - margin).max(margin),
    );
    let covered = |placement: Placement| -> f32 {
        let y = match placement {
            Placement::Top => button.top() - size.height,
            _ => button.bottom(),
        };
        let mut placed = Bounds::new(point(button.center().x - size.width / 2., y), size);
        if placed.right() > right {
            placed.origin.x -= placed.right() - right;
        }
        placed.origin.x = placed.origin.x.max(margin);
        if placed.bottom() > foot {
            placed.origin.y -= placed.bottom() - foot;
        }
        placed.origin.y = placed.origin.y.max(margin);
        let drawn = Bounds::from_corners(
            placed.origin + point(inset, inset),
            placed.bottom_right() - point(inset, inset),
        );
        controls
            .iter()
            .chain([&button])
            .map(|control| {
                let overlap = drawn.intersect(control);
                let (width, height) = (
                    f32::from(overlap.size.width),
                    f32::from(overlap.size.height),
                );
                // A popup that meets a control's edge on a pixel's rounding covers nothing.
                if width > 0.5 && height > 0.5 {
                    width * height
                } else {
                    0.
                }
            })
            .sum()
    };
    if covered(Placement::Bottom) < covered(Placement::Top) {
        Placement::Bottom
    } else {
        Placement::Top
    }
}
/// What the side of Pull requests the reason's popup takes is chosen from
/// ([`pull_requests_answer_side`]): the reason, whose sentence sizes the popup, where the button
/// and the header's and the tab strip's other controls lie in the frame, the interface font and
/// its sizes, and the window's scale, size and client inset; with the side they gave. A frame
/// that changes none of them takes that side again without laying the popup
/// out: chosen in every frame, a write's steady frames each laid out a tooltip view never drawn.
struct AnswerSide {
    reason: &'static str,
    button: Bounds<Pixels>,
    controls: Vec<Bounds<Pixels>>,
    font: SharedString,
    font_size: Pixels,
    rem: Pixels,
    scale: f32,
    viewport: Size<Pixels>,
    inset: Option<Pixels>,
    side: gpui_kit::base::Placement,
}
impl AnswerSide {
    /// Whether the side was chosen from what this frame would choose it from.
    fn holds(
        &self,
        reason: &'static str,
        button: Bounds<Pixels>,
        controls: &[Bounds<Pixels>],
        window: &Window,
        cx: &App,
    ) -> bool {
        let theme = gpui_kit::component::Theme::global(cx);
        self.reason == reason
            && self.button == button
            && self.controls == controls
            && self.font == theme.font_family
            && self.font_size == theme.font_size
            && self.rem == window.rem_size()
            && self.scale == window.scale_factor()
            && self.viewport == window.viewport_size()
            && self.inset == window.client_inset()
    }
}
#[cfg(test)]
thread_local! {
    /// How many times the reason's popup at Pull requests was laid out to choose its side.
    static ANSWER_SIDE_LAYOUTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
/// The reason's popup at Pull requests, placed on the side [`pull_requests_answer_side`] takes in
/// its own prepaint, which runs, as a deferred draw's does, once the rest of the frame has been
/// prepainted, so the button and the other controls have recorded where this frame lays them
/// out: a side chosen from the frame before could swing back and forth as the popup's side
/// moved what it was weighed against. Drawn where a keyboard press's answer is kept, by the
/// positioner the kit places the pointer's tooltip with, so the two stand on the same pixels;
/// otherwise laid out only, to choose the side the pointer's tooltip takes, which the kit's tooltip
/// overlay, registered after it at the same priority, reads as it places that tooltip later in
/// the same frame, so the frame that changes the side draws the tooltip there, also one shown
/// since before the panel was refused. The side is chosen again only in a frame that changes
/// what it is chosen from ([`AnswerSide`]); in any other the popup, unless drawn, is not laid
/// out at all.
struct PlacedAnswer {
    /// The popup, until it is laid out inside [`Self::positioned`].
    popup: Option<AnyElement>,
    /// The popup inside the kit's tooltip positioner: where it is drawn, the positioner the
    /// kit's tooltip overlay places the pointer's tooltip with, beside the button as this frame
    /// lays it out and on the side chosen, laid out and placed in this element's prepaint as
    /// the overlay's is, so the two stand at the same place by construction; otherwise laid
    /// out with the frame to size it alone, where the side is chosen again.
    positioned: Option<AnyElement>,
    /// The reason it says.
    reason: &'static str,
    button: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    controls: std::rc::Rc<std::cell::RefCell<Vec<Bounds<Pixels>>>>,
    /// Where they lay in the frame before, which the popup's layout, ahead of their recording
    /// in this frame, is decided from.
    last_controls: std::rc::Rc<std::cell::RefCell<Vec<Bounds<Pixels>>>>,
    side: std::rc::Rc<std::cell::Cell<Option<gpui_kit::base::Placement>>>,
    placed: std::rc::Rc<std::cell::RefCell<Option<AnswerSide>>>,
    drawn: bool,
}
impl IntoElement for PlacedAnswer {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for PlacedAnswer {
    /// Whether the popup was laid out with the rest of the frame.
    type RequestLayoutState = bool;
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui_kit::LayoutId, bool) {
        // Laid out with the rest of the frame, before this frame's controls record where they
        // lie: a popup not drawn is left out where the side held for the last frame's.
        let held = self.placed.borrow().as_ref().is_some_and(|placed| {
            placed.holds(
                self.reason,
                self.button.get(),
                &self.last_controls.borrow(),
                window,
                cx,
            )
        });
        // A drawn popup is laid out as it is placed, once the button has recorded where this
        // frame lays it out. Its node stands out of the flow, as the positioner does, so it
        // takes no room and no gap among the status bar's parts it is drawn among: in the flow,
        // it took a gap from the status line in each of a write's steady frames.
        if held || self.drawn {
            return (
                window.request_layout(
                    gpui::Style {
                        position: gpui::Position::Absolute,
                        ..gpui::Style::default()
                    },
                    None,
                    cx,
                ),
                false,
            );
        }
        let mut sized = gpui_kit::base::TooltipPositioner::new(self.button.get())
            .children(self.popup.take())
            .into_any_element();
        let laid = sized.request_layout(window, cx);
        self.positioned = Some(sized);
        (laid, true)
    }
    fn prepaint(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        bounds: Bounds<Pixels>,
        laid_out: &mut bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let button = self.button.get();
        let held = self.placed.borrow().as_ref().and_then(|placed| {
            placed
                .holds(self.reason, button, &self.controls.borrow(), window, cx)
                .then_some(placed.side)
        });
        // The drawn popup in the positioner the kit places the pointer's tooltip with, which
        // reads the side as it is placed below, laid out as the overlay lays its own out.
        let drawn = self.drawn.then(|| {
            let mut positioned = gpui_kit::base::TooltipPositioner::new(button)
                .placement_following(self.side.clone())
                .children(self.popup.take())
                .into_any_element();
            let size = positioned.layout_as_root(
                window.viewport_size().map(gpui::AvailableSpace::Definite),
                window,
                cx,
            );
            (positioned, size)
        });
        let side = match held {
            Some(side) => side,
            None => {
                // This frame's controls moved since the last: a popup left out is laid out now,
                // to choose from; one not drawn is never placed, so where it would stand does
                // not matter.
                let size = match (&drawn, *laid_out) {
                    (Some((_, size)), _) => *size,
                    (None, true) => bounds.size,
                    (None, false) => gpui_kit::base::TooltipPositioner::new(button)
                        .children(self.popup.take())
                        .into_any_element()
                        .layout_as_root(gpui::AvailableSpace::min_size(), window, cx),
                };
                let controls = self.controls.borrow();
                let side = pull_requests_answer_side(button, &controls, size, window);
                #[cfg(test)]
                ANSWER_SIDE_LAYOUTS.with(|layouts| layouts.set(layouts.get() + 1));
                let theme = gpui_kit::component::Theme::global(cx);
                *self.placed.borrow_mut() = Some(AnswerSide {
                    reason: self.reason,
                    button,
                    controls: controls.clone(),
                    font: theme.font_family.clone(),
                    font_size: theme.font_size,
                    rem: window.rem_size(),
                    scale: window.scale_factor(),
                    viewport: window.viewport_size(),
                    inset: window.client_inset(),
                    side,
                });
                side
            }
        };
        self.side.set(Some(side));
        // Laid out where the kit's tooltip overlay lays its positioner out, in an absolute inset-0
        // layer at the window's origin: the positioner moves the popup by whole pixels from there,
        // so the two stand on the same pixels.
        let origin = Point::default();
        self.positioned = drawn.map(|(mut positioned, _)| {
            positioned.prepaint_at(origin, window, cx);
            positioned
        });
    }
    fn paint(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut bool,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.drawn
            && let Some(positioned) = &mut self.positioned
        {
            positioned.paint(window, cx);
        }
    }
}
/// What a refused press of Pull requests says, in its tooltip, the status line and the live
/// region alike: the panel's name as its subject, so it means something heard alone, and what
/// it waits for, without implying the panel will open by itself afterwards.
pub(super) fn open_refused_sentence(reason: &str) -> SharedString {
    format!(
        "Pull requests: {}{}",
        reason[..1].to_ascii_lowercase(),
        &reason[1..]
    )
    .into()
}
impl GitTurtle {
    /// Why the panel cannot open now, or none where it can. A read of the panel's own that
    /// closing cancelled holds the window's busy spell until the executor has stopped it, so
    /// it does not refuse the panel, which opens at once with its own reads waiting behind
    /// that drain ([`Panel::load_local`]) and says why its requests wait meanwhile. A request
    /// that may have changed something, an outbound action or an account change, and any Git
    /// write or preparation still refuse it.
    pub(super) fn github_open_refusal(&self) -> Option<&'static str> {
        let busy = self.operation_busy?;
        if running_request(busy).is_some_and(RequestKind::reads_only) {
            return None;
        }
        Some(self.busy_reason())
    }

    /// The header's Pull requests as the window's busy spell leaves it: while the panel cannot
    /// open it is announced unavailable and its tooltip says why, from the spell's first frame
    /// to its last, and once the spell looks busy its label takes the disabled colour. It is
    /// never `.disabled`, which `workspace::refusing` would make it: the kit's disabled Button
    /// drops a click and Enter and leaves the Tab order, so 200 ms into a Fetch or a Push a
    /// press went unanswered ([`Self::say_github_open_refused`]) for the rest of the spell. The
    /// colour is the label's alone, so the focus ring stays whole. A refused press also answers
    /// on the button itself: the tooltip says the reason ([`open_refused_sentence`]) and stays
    /// through the press, since the status line is at the window's foot, 900 px from a pointer
    /// on the header, and Return or Space on the focused button stand the same tooltip there
    /// for the rest of the spell ([`Self::pull_requests_key_down`]). At rest a press opens the
    /// panel, and the tooltip goes with it. `compact` is the short header form, whose tooltip
    /// names the control; the tooltip is formatted only as it shows, so a frame copies none
    /// of it.
    ///
    /// While a keyboard press's answer is kept the button offers no pointer tooltip, which
    /// would say the same sentence over it: the answer stays drawn under a pointer that rests
    /// on the button, crosses it or leaves it. The answer's first frame still offers it, so
    /// GPUI, which tells a hover only to a listener drawn, tells the button the key press ended
    /// any hover it last reported, and none is left standing to end once the answer has gone,
    /// hiding whatever tooltip the overlay then holds, a neighbour's among them. A pointer that
    /// meets the button before the next frame asks for a tooltip that GPUI then never tells
    /// the pointer has left: whenever the overlay builds it, while the answer stands or once
    /// it has gone, it draws nothing, and the button's prepaint in the same frame hides it,
    /// unless the pointer rests on the button, where once the answer has gone the button's
    /// own tooltip is built in its place, so no tooltip is drawn at a button the pointer has
    /// left, a show still waiting out its delay as the answer ends included, and the next
    /// hover elsewhere waits out its own delay. The kit's overlay is hidden from here only
    /// while it holds the button's request, never another control's. Offered from the answer's
    /// second frame, an empty tooltip under a pointer resting on the button left the overlay
    /// holding the button's request, and a hover on another control took its tooltip at once,
    /// without the show delay, sliding from Pull requests.
    ///
    /// While the panel is refused the pointer's tooltip stands on the side of the button the
    /// reason's popup takes as it is placed in the same frame ([`PlacedAnswer`]), clear of the
    /// header's and the tab strip's other controls where a side leaves them clear, in every
    /// frame it is drawn, a hover that began before the refusal or before the side changed
    /// included: the kit reads the side as it places the tooltip, after the popup has chosen
    /// it, never as the hover begins. Read as the hover began, a tooltip kept the side of that
    /// frame for the whole write, over the tab strip's tabs where the answer stood below, and
    /// even a hover that began during the refusal took the side a frame late.
    pub(super) fn refusing_pull_requests(
        &self,
        open: Button,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        let reason = self.github_open_refusal();
        let refused = reason.is_some();
        // The reason's popup, measured to choose the pointer's side while no answer is kept.
        {
            let mut measure = self.github_refusal.measure.borrow_mut();
            match reason.filter(|_| self.github_refusal_kept().is_none()) {
                Some(reason) if measure.as_ref().is_some_and(|kept| kept.reason == reason) => {}
                Some(reason) => {
                    *measure = Some(KeptAnswer {
                        reason,
                        view: pull_requests_tooltip(open_refused_sentence(reason), cx),
                    })
                }
                None => *measure = None,
            }
        }
        if !refused {
            self.github_refusal.side.set(None);
        }
        let side = self.github_refusal.side.clone();
        let dimmed = refused && self.operation_shown().is_some();
        #[cfg(test)]
        crate::workspace::refusals::record("pull-requests".into(), refused, dimmed);
        let idle = if compact {
            "Pull requests · Discover pull requests and review captured changes"
        } else {
            "Discover pull requests and review captured changes"
        };
        let owner = cx.entity().downgrade();
        // Where it lies, for the answer a keyboard press gets beside it, which the answer reads
        // as it is placed later in the same frame. Keep the trigger's tooltip attached while an
        // answer stands so `TooltipLifetime` never tears down a pointer resting since Frame 1; a
        // hover that begins on Frame 2+ captures `suppressed = true` and yields an empty view that
        // prepaint hides even while the pointer rests on the button.
        let (laid, answering, answered) = (
            self.github_refusal.button.clone(),
            self.github_refusal_kept().is_some(),
            self.github_refusal.answered.clone(),
        );
        let suppressed = answering && answered.get();
        let built_empty = self.github_refusal.built_empty.clone();
        let built_suppressed = self.github_refusal.built_suppressed.clone();
        built_empty.set(false);
        built_suppressed.set(false);
        let (resting, held, hide_suppressed) =
            (laid.clone(), built_empty.clone(), built_suppressed.clone());
        let open = gpui_kit::base::ElementExt::on_prepaint(open, move |bounds, window, cx| {
            laid.set(bounds);
            answered.set(answering);
            // The overlay built the button's request, made while an answer stood, as nothing in
            // this frame, either under a pointer that has left the button or from a hover that
            // started after the answer's first frame: hand the overlay back.
            if hide_suppressed.get() || (held.get() && !pointer_rests(window, bounds)) {
                gpui_kit::component::hide_tooltip(window, cx);
            }
        });
        open.accessibility_disabled(refused)
            .when(dimmed, |open| {
                open.text_color(gpui_kit::component::Theme::global(cx).disabled_foreground())
            })
            .when(refused, |open| open.tooltip_through_press())
            .capture_key_down(cx.listener(Self::pull_requests_key_down))
            .capture_key_up(cx.listener(Self::pull_requests_key_up))
            .on_action(cx.listener(Self::pull_requests_escape))
            .tooltip_view_at(side, move |window, cx| {
                let (drawn, kept, refusal) = owner.upgrade().map_or((false, false, None), |app| {
                    let app = app.read(cx);
                    (
                        app.page == AppPage::Repository && app.repository.is_some(),
                        app.github_refusal_kept().is_some(),
                        app.github_open_refusal(),
                    )
                });
                // The header draws the button only on the Repository page, where its
                // prepaint keeps `answering` and `resting` for this frame: elsewhere they
                // are the last Repository frame's, and a request still held, under a
                // pointer in the button's old place, drew the reason over Settings and the
                // idle sentence once the write ended. A page change hides the overlay too
                // (`GitTurtle::hide_tooltip_on_page_change`).
                if !drawn {
                    return cx.new(|_| gpui::EmptyView).into();
                }
                // A pointer that met the button after the answer's first frame stays suppressed
                // even after the write ends; one that met it in the first frame draws nothing
                // beside the answer, and once the answer has gone, nothing if it has left since.
                if suppressed {
                    built_empty.set(true);
                    built_suppressed.set(true);
                    return cx.new(|_| gpui::EmptyView).into();
                }
                if kept || (answering && !pointer_rests(window, resting.get())) {
                    built_empty.set(true);
                    return cx.new(|_| gpui::EmptyView).into();
                }
                let text = refusal.map_or(SharedString::new_static(idle), open_refused_sentence);
                pull_requests_tooltip(text, cx)
            })
    }

    /// Return or Space going down on the focused Pull requests while the panel cannot open is
    /// answered at once and at the button, as a click is under the pointer
    /// ([`Self::answer_pull_requests_at_button`]), once for the press: its repeats, marked held
    /// or, under X11, sent as fresh presses with no key-up between them, answer nothing more.
    /// The button's own press, which GPUI arms on any Enter or Space key-down and makes as the
    /// key comes up, is never armed for it, so a press held until the write has ended opens
    /// nothing as it comes up. Any other key ends the press, as it ends a held key's repeats.
    fn pull_requests_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if self.github_refusal.held == Some(key) {
            window.prevent_default();
            return;
        }
        self.github_refusal.held = None;
        let key = match key {
            "enter" => "enter",
            "space" => "space",
            _ => return,
        };
        if event.keystroke.modifiers.modified() || self.page != AppPage::Repository {
            return;
        }
        let Some(reason) = self.github_open_refusal() else {
            return;
        };
        window.prevent_default();
        self.github_refusal.held = Some(key);
        self.answer_pull_requests_at_button(reason, window, cx);
    }

    /// The key-up that ends a press [`Self::pull_requests_key_down`] answered presses nothing.
    fn pull_requests_key_up(
        &mut self,
        event: &KeyUpEvent,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        if self.github_refusal.held == Some(event.keystroke.key.as_str()) {
            self.github_refusal.held = None;
            window.prevent_default();
        }
    }

    /// Escape on the focused Pull requests takes away the answer a keyboard press stands at
    /// the button ([`Self::answer_pull_requests_at_button`]), and does nothing else while it
    /// is drawn, wherever the pointer rests; otherwise it goes on to the window's Escape.
    /// Escape is bound across the window
    /// ([`crate::ClearSearch`]), and GPUI gives a key's binding the press before any key-down
    /// listener, so [`Self::pull_requests_key_down`] never hears it.
    fn pull_requests_escape(
        &mut self,
        _: &crate::ClearSearch,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.github_refusal_kept().is_none() {
            cx.propagate();
            return;
        }
        self.end_pull_requests_answer(cx);
    }

    /// Answers a keyboard press of Pull requests the panel refuses as the pointer's tooltip
    /// answers a click: the reason stands at the button in its tooltip, said again as the
    /// reason changes, until what refused the panel ends, focus leaves the button or Escape;
    /// the status line says it for [`crate::copy_feedback::RESTORE_AFTER`]
    /// ([`Self::say_github_open_refused`]), and its live region speaks it once for the press,
    /// so the tooltip is drawn out of the accessibility tree. The press hides any tooltip the
    /// pointer brought, as a key press ends a pointer's hover, and the button offers its own
    /// again only once the answer has gone ([`Self::refusing_pull_requests`]), so the two
    /// never stand one over the other. The press once answered only in the status line,
    /// 900 px from the button, and then at the button only as long as the status line, too
    /// briefly to read.
    fn answer_pull_requests_at_button(
        &mut self,
        reason: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.say_github_open_refused(reason, cx);
        gpui_kit::component::hide_tooltip(window, cx);
        self.github_refusal.at_button = Some(KeptAnswer {
            reason,
            view: pull_requests_tooltip(open_refused_sentence(reason), cx),
        });
        self.github_refusal._blur =
            Some(
                cx.on_blur(&self.pull_requests_focus, window, |this, _, cx| {
                    this.github_refusal.held = None;
                    this.end_pull_requests_answer(cx);
                }),
            );
        let app = cx.entity();
        self.github_refusal._spell = Some(cx.observe_in(&app, window, |this, _, window, cx| {
            this.follow_pull_requests_refusal(window, cx)
        }));
    }

    /// Keeps the answer at Pull requests saying why the panel is refused: built again for a
    /// reason that changed, as a write gives way to an outbound action, and taken away once
    /// nothing refuses the panel. It once kept the sentence of the spell it began in.
    fn follow_pull_requests_refusal(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(reason) = self.github_open_refusal() else {
            self.end_pull_requests_answer(cx);
            return;
        };
        if let Some(kept) = self.github_refusal.at_button.as_mut()
            && kept.reason != reason
        {
            *kept = KeptAnswer {
                reason,
                view: pull_requests_tooltip(open_refused_sentence(reason), cx),
            };
            cx.notify();
        }
    }

    /// Takes away the answer a keyboard press stands at the button, if any. The kit's overlay is
    /// left as it is: a request the button made while the answer stood is built as nothing and
    /// hidden in the next frame the overlay builds it under a pointer that has left the button
    /// ([`Self::refusing_pull_requests`]), and under a pointer resting there it becomes the
    /// button's own tooltip. Hidden here while the overlay had last built the button's request,
    /// a pointer resting on the button lost its tooltip as the write ended, and a show still
    /// waiting out its delay drew the button's tooltip at a button the pointer had left.
    fn end_pull_requests_answer(&mut self, cx: &mut Context<Self>) {
        self.github_refusal._spell = None;
        if self.github_refusal.at_button.take().is_some() {
            cx.notify();
        }
    }

    /// The answer a keyboard press of Pull requests stands at the button while the panel is
    /// still refused ([`Self::answer_pull_requests_at_button`]), drawn wherever the pointer
    /// rests, in the words of the reason that refuses it now.
    fn github_refusal_kept(&self) -> Option<&AnyView> {
        self.github_refusal
            .at_button
            .as_ref()
            .filter(|_| self.github_open_refusal().is_some())
            .map(|kept| &kept.view)
    }

    /// Says why a press could not open the panel, as the status line's text while it is
    /// fresh, for [`crate::copy_feedback::RESTORE_AFTER`], as a write's outcome is, and in the
    /// button's tooltip. Nothing else on screen changes.
    fn say_github_open_refused(&mut self, reason: &'static str, cx: &mut Context<Self>) {
        self.github_refusal.turns = self.github_refusal.turns.wrapping_add(1);
        let expiry = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(crate::copy_feedback::RESTORE_AFTER)
                .await;
            let _ = this.update(cx, |this, cx| {
                this.github_refusal.note = None;
                cx.notify();
            });
        });
        // Dropped, not set aside, as the refusal changes: a reason going back to this one
        // within the note's time once brought the first press's sentence back.
        let watch = cx.observe(&cx.entity(), |this, _, cx| {
            if let Some(note) = &this.github_refusal.note
                && this.github_open_refusal() != Some(note.cause)
            {
                this.github_refusal.note = None;
                cx.notify();
            }
        });
        self.github_refusal.note = Some(OpenRefusalNote {
            turn: self.github_refusal.turns,
            cause: reason,
            reason: open_refused_sentence(reason),
            _expiry: expiry,
            _watch: watch,
        });
        cx.notify();
    }

    /// The note a refused press leaves while it is fresh, dropped, not renamed, once another
    /// reason refuses the panel, as an outbound action follows a write, or none does: the press
    /// was refused for the reason it says ([`Self::say_github_open_refused`]). Kept, it went on
    /// saying the write's for up to [`crate::copy_feedback::RESTORE_AFTER`] while the answer at
    /// the button said the action's; set aside instead, it came back as the write's reason did
    /// within that time, and while nothing refused the panel its live region stayed drawn.
    fn github_refusal_note(&self) -> Option<&OpenRefusalNote> {
        self.github_refusal.note.as_ref()
    }

    /// The refusal the status line reads while it is fresh and the panel is still refused: a
    /// read's error and a write's fresh outcome keep the line, and it is announced beside them
    /// ([`Self::github_refusal_announcement`]). A "Wait for…" could otherwise stay up for
    /// [`crate::copy_feedback::RESTORE_AFTER`] after the write it waited for had ended.
    pub(super) fn github_refusal_line(&self) -> Option<&str> {
        let note = self.github_refusal_note()?;
        (self.page == AppPage::Repository
            && self.error.is_none()
            && self.fresh_outcome().is_none()
            && self.github_open_refusal().is_some())
        .then_some(note.reason.as_ref())
    }

    /// The status live region that says why a press could not open the panel, a fresh node
    /// for each press, as the narrow rail's refusal is: nothing else on screen changes, and
    /// a repeated refusal would otherwise go unheard. Its text is the node's name and its
    /// value, which AT-SPI and macOS announce respectively. It draws nothing. Beside it, out
    /// of the button's node, whose name it would otherwise join, stands the tooltip that
    /// answers a keyboard press at the button ([`Self::answer_pull_requests_at_button`]),
    /// placed by the positioner the kit places the pointer's with, on the side of the button
    /// [`pull_requests_answer_side`] takes ([`PlacedAnswer`]), and left out
    /// of the accessibility tree with all it holds, the kit's tooltip node among them: the
    /// live region has spoken it, and a reader that reached it would say it a second time.
    pub(super) fn github_refusal_announcement(&self) -> Vec<AnyElement> {
        /// The kit's tooltip overlay's priority, so the answer stands where the pointer's would.
        const TOOLTIP_PRIORITY: usize = 200;
        let mut drawn = Vec::new();
        if let Some(note) = self.github_refusal_note() {
            drawn.push(
                crate::native_accessibility::recorded(
                    div()
                        .id(("github-open-refused", note.turn))
                        .debug_selector(|| "github-open-refused".into())
                        .role(Role::Status)
                        .polite()
                        .aria_label(note.reason.clone())
                        .aria_value(note.reason.clone())
                        .absolute()
                        .size(px(1.))
                        .overflow_hidden(),
                )
                .into_any_element(),
            );
        }
        let kept = self.github_refusal_kept().cloned();
        let measure = self.github_refusal.measure.borrow();
        let measured = self.github_open_refusal().and_then(|reason| {
            measure
                .as_ref()
                .filter(|measured| measured.reason == reason)
                .map(|measured| measured.view.clone())
        });
        let reason = self.github_open_refusal();
        let popup = match (kept, measured) {
            (Some(answer), _) => Some((
                crate::native_accessibility::hidden_from_assistive_technology(
                    div()
                        .id("pull-requests-answer")
                        .debug_selector(|| "pull-requests-answer".into())
                        .child(answer),
                    true,
                )
                .into_any_element(),
                true,
            )),
            (None, Some(measured)) => Some((div().child(measured).into_any_element(), false)),
            (None, None) => None,
        };
        if let (Some((popup, kept)), Some(reason)) = (
            popup.filter(|_| self.page == AppPage::Repository && self.repository.is_some()),
            reason,
        ) {
            drawn.push(
                deferred(PlacedAnswer {
                    popup: Some(popup),
                    positioned: None,
                    reason,
                    button: self.github_refusal.button.clone(),
                    controls: self.github_refusal.controls.clone(),
                    last_controls: self.github_refusal.last_controls.clone(),
                    side: self.github_refusal.side.clone(),
                    placed: self.github_refusal.placed.clone(),
                    drawn: kept,
                })
                .with_priority(TOOLTIP_PRIORITY)
                .into_any_element(),
            );
        }
        drawn
    }

    /// Forgets where the header's and the tab strip's controls lay in the frame before, as the
    /// tab strip, the first of their rows, is built for a frame ([`OpenRefusal::controls`]).
    pub(super) fn begin_header_controls(&self) {
        let mut controls = self.github_refusal.controls.borrow_mut();
        let mut last = self.github_refusal.last_controls.borrow_mut();
        std::mem::swap(&mut *last, &mut *controls);
        controls.clear();
    }

    /// `control`, one of the header's or the tab strip's, recording where it is prepainted in
    /// this frame, where its clip leaves it shown, which the reason's popup at Pull requests
    /// stands clear of ([`OpenRefusal::controls`]). For an element whose own children decide
    /// nothing of its size; [`Self::framed_header_control`] for any other.
    pub(super) fn header_control<E: ParentElement>(&self, control: E) -> E {
        let controls = self.github_refusal.controls.clone();
        gpui_kit::base::ElementExt::on_prepaint(control, move |bounds, window, _| {
            let shown = bounds.intersect(&window.content_mask().bounds);
            if shown.size.width > px(0.) && shown.size.height > px(0.) {
                controls.borrow_mut().push(shown);
            }
        })
    }

    /// [`Self::header_control`] for a control a child of its own would change, such as a
    /// Button with no label, which the kit sizes as a square only while it holds no child, or
    /// one that takes no child: a frame around it, as wide and as tall as it, records it.
    pub(super) fn framed_header_control(&self, control: impl IntoElement) -> Div {
        self.header_control(div().flex().flex_shrink_0().child(control))
    }

    /// Open the panel from the header's Pull requests button, full or
    /// compact, which closing returns focus to.
    /// A press by Return or Space that went down while the panel could open and comes up
    /// refused is answered at the button too, as [`Self::pull_requests_key_down`] answers one
    /// refused as it goes down.
    pub(super) fn open_github_from_header(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == AppPage::Repository
            && window.last_input_was_keyboard()
            && let Some(reason) = self.github_open_refusal()
        {
            self.answer_pull_requests_at_button(reason, window, cx);
            return;
        }
        let opener = self.pull_requests_focus.clone();
        self.open_github_returning_to(Some(opener), window, cx);
    }
    /// Returns once the panel's local read, which [`Self::open_github`]
    /// starts once the dialog's frame is drawn, has landed and been drawn. It
    /// runs on the app's operation executor, a thread `run_until_parked`
    /// cannot wait for: once it drains the read has answered, which holds the
    /// test clock, and the reply lands as the test parks.
    #[cfg(test)]
    pub(crate) fn github_local_read_lands(app: &Entity<Self>, cx: &mut VisualTestContext) {
        crate::views::tests::draw(cx);
        app.read_with(cx, |app, _| app.operations.drain());
        crate::views::tests::draw(cx);
    }

    /// Open the panel from the command palette, which has already returned
    /// focus to what it opened over, or from anywhere else: closing returns
    /// focus to what is focused now.
    pub(super) fn open_github(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let previous = window.focused(cx);
        self.open_github_returning_to(previous, window, cx);
    }
    fn open_github_returning_to(
        &mut self,
        opener: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page != AppPage::Repository {
            return;
        }
        // Answered now or not at all: a press that cannot open the panel says why and leaves
        // everything as it was, and no open waits to happen once the person has moved on.
        if let Some(reason) = self.github_open_refusal() {
            self.say_github_open_refused(reason, cx);
            return;
        }
        let Some(repo) = self.repository.clone() else {
            return;
        };
        // Closing returns focus here, and so does the repair a frame after
        // the dialog closes. The window's root shows no focus, so with
        // nothing else focused the mode's own list takes it instead.
        self.modal_return_focus = opener.filter(|focus| *focus != self.app_focus);
        let branch = self.remote_branch.read(cx).value().to_string();
        let host = Rc::new(AppGithubHost::from_owner(self, cx));
        let form = open_panel_dialog(host, repo, branch, window, cx);
        let keyed = {
            let panel = form.read(cx);
            [
                (
                    panel.review.file_focus.clone(),
                    shortcuts::DialogKeys::GithubFiles,
                ),
                (
                    panel.review.line_focus.clone(),
                    shortcuts::DialogKeys::GithubPatch,
                ),
                (
                    panel.conversations.confirm_focus.clone(),
                    shortcuts::DialogKeys::GithubConfirmation,
                ),
            ]
        };
        for (focus, keys) in &keyed {
            self.dialog_hints.register(focus, *keys);
        }
    }

    /// Submits a request of the panel over `repository`, of `kind`, on the
    /// operation executor, where it runs as the window's busy spell until it
    /// answers, as a write does, labelled with the kind's busy line: Git
    /// writes and preparations refuse meanwhile and say they wait for the
    /// GitHub request ([`Self::busy_reason`]), its Cancel is the operation
    /// bar's, and a working-state read asked for meanwhile waits for it,
    /// then runs as it ends ([`Self::read_deferred_working`]). That holds
    /// after the panel has closed and dropped its reply, as closing during a
    /// read does, since the executor runs the request until it stops. Such a
    /// read once queued behind a review being sent, with nothing saying why,
    /// for as long as GitHub took to answer. Returns the request's control
    /// and its reply, or, submitting nothing while another write,
    /// preparation or request runs, why it waits.
    fn submit_github_request<T: Send + 'static>(
        &mut self,
        kind: RequestKind,
        repository: std::path::PathBuf,
        operation: impl FnOnce(OperationControl) -> anyhow::Result<T> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<
        (
            OperationControl,
            futures::channel::oneshot::Receiver<anyhow::Result<T>>,
        ),
        &'static str,
    > {
        if self.operation_busy.is_some() {
            return Err(self.busy_reason());
        }
        let label = kind.label();
        let control = self.begin_operation_control(window, cx);
        let worker_control = control.clone();
        let response = self.operations.submit(move || operation(worker_control));
        self.operation_busy = Some(label);
        self.operation_repository = Some(repository);
        let (reply, replied) = futures::channel::oneshot::channel();
        cx.spawn_in(window, async move |this, cx| {
            let result = response
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!(INTERRUPTED)));
            let _ = this.update_in(cx, |this, window, cx| {
                if this.operation_busy == Some(label) {
                    this.operation_busy = None;
                    this.operation_repository = None;
                    this.finish_operation_control(window, cx);
                }
                this.read_deferred_working(window, cx);
                cx.notify();
            });
            let _ = reply.send(result);
        })
        .detach();
        cx.notify();
        Ok((control, replied))
    }
}

/// Submits a request of `kind` over `app`'s repository, as the panel sends
/// one, that answers at once once the operation executor runs it, for a
/// test of what the window says while a request runs: hold the executor
/// first to keep it running.
#[cfg(test)]
pub(crate) fn submit_test_request(
    app: &mut GitTurtle,
    kind: RequestKind,
    window: &mut Window,
    cx: &mut Context<GitTurtle>,
) {
    let repository = app.path.clone().expect("a repository");
    let submitted = app.submit_github_request(kind, repository, |_| anyhow::Ok(()), window, cx);
    assert!(submitted.is_ok(), "{kind:?}: nothing else runs");
}

/// Opens the panel over `app`'s repository on the offline review fixture,
/// listing its two PRs with the first one open, as the native review shows
/// it (`width_walk`). The caller settles the window.
#[cfg(test)]
pub(crate) fn open_offline_fixture(app: &Entity<GitTurtle>, window: &mut Window, cx: &mut App) {
    open_offline_fixture_with(app, window, cx, |_| {});
}

/// [`open_offline_fixture`], `prepare` changing the panel before it opens; the panel.
#[cfg(test)]
fn open_offline_fixture_with(
    app: &Entity<GitTurtle>,
    window: &mut Window,
    cx: &mut App,
    prepare: impl FnOnce(&mut Panel),
) -> Entity<Panel> {
    let repo = app.read(cx).repository.clone().unwrap();
    let host = Rc::new(AppGithubHost::new(app, cx));
    let panel = cx.new(|cx| Panel::new(host, repo, "main".into(), window, cx));
    let pull = github::review::fixture_pull(false);
    let mut other = pull.clone();
    other.number = 43;
    panel.update(cx, |panel, cx| {
        panel.rows = vec![pull.clone(), other];
        panel.review.fixture = true;
        panel.account = Some("offline-reviewer".into());
        panel.pull = Some(pull);
        panel.notice = Some("Fixture PRs refreshed.".into());
        prepare(panel);
        panel.close(window, cx);
    });
    app.update(cx, |app, cx| app.open_github(window, cx));
    panel
}

/// [`open_offline_fixture`] on its PR's Overview with every bordered pane it draws: the
/// connection pane open, the conversations read and a reply to the first one open and
/// reviewed, so its confirmation shows. For the layout grid; the body's scroll.
#[cfg(test)]
pub(crate) fn open_offline_fixture_panes(
    app: &Entity<GitTurtle>,
    window: &mut Window,
    cx: &mut App,
) -> ScrollHandle {
    let identity = github::review::fixture_pull(false)
        .capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let page = Client(UiTransport::Fixture { moved: false })
        .review_threads(&identity, None, &OperationControl::default())
        .unwrap();
    let target = page.items[0].target.clone();
    let reply = target.clone();
    let panel = open_offline_fixture_with(app, window, cx, move |panel| {
        panel.review.show_list = false;
        panel.review.section = Section::Overview;
        panel.review.connection_open = true;
        panel.receive_threads(page, None);
        panel.conversations.active = Some(reply);
    });
    // Opening clears a confirmation.
    panel.update(cx, |panel, cx| {
        panel.confirm = Some(Confirmation {
            account: target.account.clone(),
            action: Action::Reply {
                target,
                body: "Fixture reply".into(),
            },
        });
        cx.notify();
    });
    panel.read(cx).review.body_scroll.clone()
}

#[cfg(test)]
#[path = "github_view_tests/mod.rs"]
mod tests;
