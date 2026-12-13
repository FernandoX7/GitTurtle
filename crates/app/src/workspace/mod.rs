use crate::*;
use gitturtle_core::ChangeArea;
pub(crate) use gitturtle_ui::{
    BUSY_REASON, PlaceholderFit, WaitingTooltip, placeholder_fit, refusing, refusing_input,
    text_tooltip, waiting_tooltip,
};
#[cfg(test)]
pub(crate) use gitturtle_ui::{WAITING_TEXTS_FORMATTED, cut_to_fit, refusals};
use gpui_kit::base::ElementExt as _;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy)]
pub(crate) enum WorkingRow {
    Heading(ChangeArea, usize),
    Directory(usize, ChangeArea),
    File(usize, ChangeArea),
}

#[cfg(test)]
thread_local! {
    /// The layout state the Working inspector last drew with, for tests.
    pub(crate) static WORKING_LAYOUT_STATE: std::cell::Cell<Option<EntityId>> =
        const { std::cell::Cell::new(None) };
}

pub(crate) struct WorkingInspectorLayout {
    pub(in crate::workspace) height: Pixels,
    /// The inspector's width as last laid out, which its rows fit
    /// (`WorkingForms`).
    pub(in crate::workspace) width: Pixels,
    pub(in crate::workspace) list_size: Option<Size<Pixels>>,
    /// The whole inspector's height as last laid out, which no form of its
    /// rows changes, so it can choose the form (`WorkingFit`).
    pub(in crate::workspace) inspector: Pixels,
    /// Where the composer's stops lay below the body's top, as far as the
    /// list's floor and the composer's rows place them, in the last frame
    /// where the list and the composer scrolled together
    /// (`GitTurtle::render_working_body`): the title, the description,
    /// Retry, Set your commit identity and Commit.
    pub(in crate::workspace) scrolled_stops: Option<[f32; 5]>,
    /// The focus handles of the controls in the file list's rows, and where
    /// the one holding focus lies ([`RowControls`]).
    pub(in crate::workspace) row_controls: RowControls,
}

// Tab and Shift+Tab on the Working page, while the list's rows' controls take
// their turn before the toolkit's own order goes on
// (`GitTurtle::tab_working_row_stops`). The toolkit's own Tab actions are
// private to it, so the window's root binds its own in a deeper key context,
// which a press tries first, and passes on what it does not move. The stop
// after the list is the composer's first only where the composer is drawn:
// with an operation in progress it lies outside the Working body, and a
// binding there left its Shift+Tab to the window's own order, which goes
// straight to the list. Only the window's root holds every such stop.
gpui_kit::actions!(gitturtle_working, [NextWorkingStop, PreviousWorkingStop]);

/// The key context the window's root adds while Working Changes shows, in
/// which Tab and Shift+Tab reach [`NextWorkingStop`] and
/// [`PreviousWorkingStop`] before the window's own.
const WORKING_PAGE: &str = "GitTurtleWorkingPage";

/// The window root's key context while Working Changes shows.
pub(crate) const WORKING_ROOT: &str = "GitTurtle GitTurtleWorkingPage";

/// Marks an application whose keymap holds the Working page's bindings.
struct WorkingKeysBound;

impl Global for WorkingKeysBound {}

/// Binds Tab and Shift+Tab in the Working page's key context, once in each
/// application, as the inspector is first rendered.
pub(in crate::workspace) fn bind_working_keys(cx: &mut App) {
    if cx.has_global::<WorkingKeysBound>() {
        return;
    }
    cx.set_global(WorkingKeysBound);
    cx.bind_keys([
        KeyBinding::new("tab", NextWorkingStop, Some(WORKING_PAGE)),
        KeyBinding::new("shift-tab", PreviousWorkingStop, Some(WORKING_PAGE)),
    ]);
}

/// The focus handles of the controls in the file list's rows, a file's
/// Stage or Unstage and a section heading's Stage all or Unstage all, each
/// the same in every frame that draws its row, and where the one holding
/// focus lies in the frame being painted, which the floor's fades stop
/// short of (`floor_fades`). None is in GPUI's own Tab order: the list is
/// one stop, and Tab from it walks the selected row's control and the
/// headings' in the order `GitTurtle::tab_working_row_stops` gives them.
/// Keyed by the kit inside each Button, a
/// control's handle was out of the list's reach, so the floor's fades lay
/// over a focused Stage's ring at the floor's edge. A handle whose row the
/// last frame did not draw is given up, unless it holds focus while its
/// row is still among the list's rows, scrolled out of view, so focus there
/// stays on it and shows again with its row, as a revealing container
/// keeps its controls' handles (`FocusReveal::focus`). One that holds focus
/// as its row leaves the list, as a Stage's file moves to Staged, is given
/// up too, and focus goes to the list itself: kept, it went to the row's
/// Stage when a refresh brought the row back, which took the ring, and
/// Enter staged the file again. Rows that land from the path filter, and a
/// failed status read or a failed preparation of the rows that takes every
/// row away, hand that focus on before the frame that draws the list without
/// that row (`GitTurtle::release_departed_row_control`); the list's render
/// hands it on in that frame's deferred work only where the rows go
/// otherwise, as a tab's rows replaced as another repository opens, and that
/// one frame draws no ring.
#[derive(Clone, Default)]
pub(crate) struct RowControls(Rc<RefCell<RowControlsState>>);

/// The row whose control a handle tracks, as the list's rows name it.
#[derive(Clone)]
pub(in crate::workspace) enum RowControl {
    /// A section heading's Stage all or Unstage all.
    Heading(ChangeArea),
    /// A file's Stage or Unstage, by its path in its area.
    File(std::path::PathBuf, ChangeArea),
}

/// A stop past the Working list itself in Tab's order
/// (`GitTurtle::working_row_stops`): its control's key among the
/// [`RowControls`], the row it stands in, and that row's place in the list.
pub(in crate::workspace) struct RowStop {
    pub(in crate::workspace) id: ElementId,
    pub(in crate::workspace) row: RowControl,
    pub(in crate::workspace) position: usize,
}

/// The key and selector of the Stage all or Unstage all in `area`'s heading.
pub(in crate::workspace) fn heading_control(area: ChangeArea) -> &'static str {
    match area {
        ChangeArea::Staged => "unstage-all",
        ChangeArea::Unstaged => "stage-all",
    }
}

/// A row control's handle, the row it stands in, where the list last drew
/// that row, and whether the frame being drawn has drawn it.
struct KeptControl {
    focus: FocusHandle,
    row: RowControl,
    position: usize,
    drawn: bool,
}

#[derive(Default)]
struct RowControlsState {
    /// Each control's handle by its row's id.
    handles: std::collections::HashMap<ElementId, KeptControl>,
    /// The bounds of the control holding focus, as its row was prepainted in
    /// the frame being drawn; none where no row drawn holds it.
    focused: Option<Bounds<Pixels>>,
    /// Whether the rows' form draws a file's control (`WorkingForms`), as
    /// the list last rendered, for keys that land between frames.
    file_action: bool,
    /// The list pane's inner bounds as the frame paints it
    /// (`record_pane`).
    pane: Option<Bounds<Pixels>>,
}

impl RowControls {
    /// For the list's render, in each frame before its rows are drawn: gives
    /// up the handles of the controls the last frame did not draw, but one
    /// holding focus whose row the list still holds (`listed`), and forgets
    /// where the focused one lay. A handle holding focus whose row has left
    /// the list is given up whether or not the last frame drew it, and focus
    /// goes to the list itself (`list`), as it does when the selected row
    /// leaves, in the frame's deferred work: only the focused handle asks
    /// whether its row is listed, from where the list last drew it, so a
    /// list draws its rows at no cost for the others. `file_action` is
    /// whether this frame's rows draw a file's control.
    pub(in crate::workspace) fn begin(
        &self,
        listed: impl Fn(&RowControl, usize) -> bool,
        list: &FocusHandle,
        file_action: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut departed = None;
        {
            let mut state = self.0.borrow_mut();
            state.file_action = file_action;
            state.handles.retain(|_, kept| {
                let drawn = std::mem::take(&mut kept.drawn);
                if !kept.focus.is_focused(window) {
                    return drawn;
                }
                if listed(&kept.row, kept.position) {
                    return true;
                }
                departed = Some(kept.focus.clone());
                false
            });
            state.focused = None;
        }
        if let Some(departed) = departed {
            let list = list.clone();
            window.defer(cx, move |window, cx| {
                if departed.is_focused(window) {
                    window.focus(&list, cx);
                }
            });
        }
    }

    /// The handle of the control in the row `id`, drawn at `position` among
    /// the list's rows, which a Button takes through `track_focus`; `row`
    /// names that row the first time.
    pub(in crate::workspace) fn focus(
        &self,
        id: ElementId,
        row: impl FnOnce() -> RowControl,
        position: usize,
        cx: &App,
    ) -> FocusHandle {
        let mut state = self.0.borrow_mut();
        let kept = state.handles.entry(id).or_insert_with(|| KeptControl {
            focus: cx.focus_handle(),
            row: row(),
            position,
            drawn: false,
        });
        kept.position = position;
        kept.drawn = true;
        kept.focus.clone()
    }

    /// `control`, a row's Stage or Unstage or a heading's Stage all or
    /// Unstage all, in the wrapper whose bounds stand for it, its only child:
    /// where `focus`, the handle it tracks, holds focus as its row is
    /// rendered, the wrapper records where it lies as it is prepainted. A
    /// focus change draws the list again, so no other row listens, and the
    /// wrapper reads the control's own bounds wherever it stands in its row.
    /// The travelling copy of a row in flight tracks no handle (`focus`
    /// none): its control would have tracked the one its row's does.
    pub(in crate::workspace) fn control(
        controls: Option<&Self>,
        control: impl IntoElement,
        focus: Option<&FocusHandle>,
        window: &Window,
    ) -> Div {
        let wrapper = div().flex_none().flex().child(control);
        match controls.filter(|_| focus.is_some_and(|focus| focus.is_focused(window))) {
            Some(controls) => {
                let this = controls.clone();
                wrapper.on_children_prepainted(move |bounds, _, _| {
                    if let Some(control) = bounds.first() {
                        this.0.borrow_mut().focused = Some(*control);
                    }
                })
            }
            None => wrapper,
        }
    }

    /// Where the control holding focus lies in the frame being painted, if
    /// the list drew it.
    pub(in crate::workspace) fn focused(&self) -> Option<Bounds<Pixels>> {
        self.0.borrow().focused
    }

    /// Whether the handle holding focus stands in a row that `listed`,
    /// asked from where the list last drew that row, no longer finds.
    pub(in crate::workspace) fn departed(
        &self,
        listed: impl Fn(&RowControl, usize) -> bool,
        window: &Window,
    ) -> bool {
        self.0
            .borrow()
            .handles
            .values()
            .any(|kept| kept.focus.is_focused(window) && !listed(&kept.row, kept.position))
    }

    /// Whether the rows' form last drew a file's control.
    pub(in crate::workspace) fn file_action(&self) -> bool {
        self.0.borrow().file_action
    }

    /// The key of the control holding focus, if one of these does.
    pub(in crate::workspace) fn holding(&self, window: &Window) -> Option<ElementId> {
        self.0
            .borrow()
            .handles
            .iter()
            .find(|(_, kept)| kept.focus.is_focused(window))
            .map(|(id, _)| id.clone())
    }

    /// The handle of the control holding focus, if one of these does.
    pub(in crate::workspace) fn held_handle(&self, window: &Window) -> Option<FocusHandle> {
        self.0
            .borrow()
            .handles
            .values()
            .find(|kept| kept.focus.is_focused(window))
            .map(|kept| kept.focus.clone())
    }

    /// Records the list pane's inner bounds as this frame paints it, for the
    /// outline drawn after the body's content ([`list_edge`]).
    pub(in crate::workspace) fn record_pane(&self, bounds: Bounds<Pixels>) {
        self.0.borrow_mut().pane = Some(bounds);
    }

    /// The list pane's inner bounds, as [`Self::record_pane`] recorded them.
    pub(in crate::workspace) fn pane(&self) -> Option<Bounds<Pixels>> {
        self.0.borrow().pane
    }

    /// Whether one of these handles holds focus.
    pub(in crate::workspace) fn hold_focus(&self, window: &Window) -> bool {
        self.0
            .borrow()
            .handles
            .values()
            .any(|kept| kept.focus.is_focused(window))
    }

    /// The control holding focus, named by its selector: `working-stage-N`
    /// for a file's, `unstage-all` or `stage-all` for a heading's.
    #[cfg(test)]
    pub(in crate::workspace) fn focused_selector(&self, window: &Window) -> Option<String> {
        self.0
            .borrow()
            .handles
            .values()
            .find(|kept| kept.focus.is_focused(window))
            .map(|kept| match kept.row {
                RowControl::File(..) => format!("working-stage-{}", kept.position),
                RowControl::Heading(area) => heading_control(area).to_string(),
            })
    }
}

/// Whether the list/composer body, `height` tall, takes the short form, with
/// the composer's tighter rhythm and heading. The form also shapes the
/// controls above the body, so it is chosen before layout from the body's
/// height as last laid out.
pub(in crate::workspace) fn short_body(height: Pixels) -> bool {
    height < px(560.)
}

/// The Working inspector's list/composer body. It takes the height the
/// controls above it leave, at least `min`, and builds its list and composer
/// as it is prepainted, for the height it has in that frame
/// (`GitTurtle::render_working_body`), as `uniform_list` builds its rows: a
/// line that comes or goes above it moves nothing in it a frame late. Sized
/// from the frame before, the composer was 23 px taller for one frame after
/// "Filtering working paths…" left the controls.
pub(in crate::workspace) struct WorkingBody {
    pub(in crate::workspace) app: Entity<GitTurtle>,
    pub(in crate::workspace) min: Pixels,
    pub(in crate::workspace) parts: Option<WorkingBodyParts>,
}

/// What the body is built from that its height does not change, chosen as
/// the inspector renders.
pub(in crate::workspace) struct WorkingBodyParts {
    /// Where the body's size is recorded for what is chosen before layout.
    pub(in crate::workspace) layout: Entity<WorkingInspectorLayout>,
    /// The file list, but for the height the body gives it.
    pub(in crate::workspace) pane: Stateful<Div>,
    pub(in crate::workspace) short: bool,
    pub(in crate::workspace) forms: WorkingForms,
    pub(in crate::workspace) fit: WorkingFit,
    /// The scroll cue's gutter the body keeps at its right, which `forms`
    /// and the composer's rows are fitted beside; nothing where the body did
    /// not scroll as last laid out.
    pub(in crate::workspace) gutter: Pixels,
    pub(in crate::workspace) metrics: ComposerMetrics,
    /// The composer's fields' rows but the description's field
    /// (`GitTurtle::composer_rows`).
    pub(in crate::workspace) rows: Pixels,
    /// Where its stops below the title begin among those rows.
    pub(in crate::workspace) stops: ComposerStops,
    /// The Description section's own rows
    /// (`GitTurtle::description_section`).
    pub(in crate::workspace) section: Pixels,
    /// The commit title's committed length (`GitTurtle::title_length`).
    pub(in crate::workspace) title_length: usize,
    /// The file list's least height.
    pub(in crate::workspace) floor: f32,
    /// Whether the composer is drawn, not an operation's banner.
    pub(in crate::workspace) composer: bool,
    /// Whether the list draws rows, which may overflow it.
    pub(in crate::workspace) listed: bool,
    pub(in crate::workspace) staged: usize,
    pub(in crate::workspace) busy: bool,
    pub(in crate::workspace) identity_ready: bool,
    pub(in crate::workspace) shown: bool,
    pub(in crate::workspace) conflicted: bool,
    /// Whether Commit is refused for a reason of its own, whatever the
    /// window's busy spell: nothing staged, a conflict, no identity or no
    /// title.
    pub(in crate::workspace) commit_unavailable: bool,
    pub(in crate::workspace) commit_disabled: bool,
    pub(in crate::workspace) commit_refused: bool,
}

impl IntoElement for WorkingBody {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for WorkingBody {
    type RequestLayoutState = ();
    /// The list and the composer, laid out in the body's bounds.
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        // `flex_1`, at least `min` tall.
        let style = Style {
            flex_grow: 1.,
            flex_shrink: 1.,
            flex_basis: relative(0.).into(),
            min_size: Size {
                width: Length::Auto,
                height: self.min.into(),
            },
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let parts = self.parts.take()?;
        let mut body = self.app.update(cx, |app, cx| {
            app.render_working_body(parts, bounds.size, window, cx)
        });
        body.layout_as_root(
            size(
                AvailableSpace::Definite(bounds.size.width),
                AvailableSpace::Definite(bounds.size.height),
            ),
            window,
            cx,
        );
        body.prepaint_at(bounds.origin, window, cx);
        Some(body)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        body: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(body) = body {
            body.paint(window, cx);
        }
    }
}

/// Test-only: a 21 px line drawn above the Working inspector's list/composer
/// body, as "Filtering working paths…" was while a write's rows were
/// prepared, and a record of where each frame the window draws lays the list
/// and the composer out (`GitTurtle::working_probe`), so a test can check
/// that nothing in the body is laid out for the height it had a frame
/// before. A test window draws a frame that a layout asks for at once,
/// inside the update that asked, so `debug_bounds` read after that update
/// sees only the last of them.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct WorkingProbe {
    pub(crate) line: std::cell::Cell<ProbeLine>,
    /// A record of each frame drawn while the probe is not `Off`.
    pub(crate) frames: std::rc::Rc<RefCell<Vec<ProbeFrame>>>,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum ProbeLine {
    /// No line, no record.
    #[default]
    Off,
    /// No line; each frame is recorded.
    Watch,
    /// The line in one frame, the first drawn while rows are prepared,
    /// then `Watch`.
    Once,
    /// The line in every frame.
    Steady,
}

/// Test-only: where one frame laid the list and the composer out, inside
/// their borders, and whether it drew the probe line above them.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ProbeFrame {
    pub(crate) line: bool,
    pub(crate) list: Option<Bounds<Pixels>>,
    pub(crate) composer: Option<Bounds<Pixels>>,
    /// The composer's rows, inside the room they keep at its right.
    pub(crate) rows: Option<Bounds<Pixels>>,
    /// The focus ring the list drew as the frame was painted, on its own
    /// edge or around the row control holding focus; none where it drew
    /// neither.
    pub(crate) ring: Option<&'static str>,
}

#[cfg(test)]
impl WorkingProbe {
    /// Records a frame and says whether it draws the line, while rows are
    /// prepared where `pending`.
    pub(in crate::workspace) fn frame(&self, pending: bool) -> bool {
        let line = match self.line.get() {
            ProbeLine::Off => return false,
            ProbeLine::Watch => false,
            ProbeLine::Steady => true,
            ProbeLine::Once => {
                if pending {
                    self.line.set(ProbeLine::Watch);
                }
                pending
            }
        };
        self.frames.borrow_mut().push(ProbeFrame {
            line,
            ..ProbeFrame::default()
        });
        line
    }

    /// A canvas over what `part` names in a frame's record, the list, the
    /// composer or the composer's rows, which records where this frame laid
    /// it out.
    pub(in crate::workspace) fn recorder(
        &self,
        part: fn(&mut ProbeFrame) -> &mut Option<Bounds<Pixels>>,
    ) -> Option<impl IntoElement + use<>> {
        let frames = self.frames.clone();
        (self.line.get() != ProbeLine::Off).then(|| {
            canvas(
                move |bounds, _, _| {
                    if let Some(frame) = frames.borrow_mut().last_mut() {
                        *part(frame) = Some(bounds);
                    }
                },
                |_, _, _, _| (),
            )
            .absolute()
            .inset_0()
        })
    }

    /// A canvas that records which focus ring the list draws as the frame
    /// is painted: its own edge, where `ring` shows `list`, or the ring of
    /// the row control holding focus, which a focused Button draws, where
    /// the list drew that control (`controls`).
    pub(in crate::workspace) fn ring_recorder(
        &self,
        ring: crate::focus_ring::FocusRing,
        list: FocusHandle,
        controls: RowControls,
    ) -> Option<impl IntoElement + use<>> {
        let frames = self.frames.clone();
        (self.line.get() != ProbeLine::Off).then(|| {
            canvas(
                |_, _, _| (),
                move |_, _, _, _| {
                    if let Some(frame) = frames.borrow_mut().last_mut() {
                        frame.ring = if ring.shows(&list) {
                            Some("the list's edge")
                        } else if controls.focused().is_some() {
                            Some("a row's control")
                        } else {
                            None
                        };
                    }
                },
            )
            .absolute()
            .inset_0()
        })
    }
}

/// A Git write's outcome in the status line ([`GitTurtle::record_outcome`]),
/// held while the control that asked confirms it. Window-lived and never
/// retained by a tab: it is drawn only while its repository is shown, and
/// its timer ends it.
pub(crate) struct StatusOutcome {
    repository: PathBuf,
    text: String,
    _expiry: Task<()>,
}

/// The Changes header's height in the full form.
pub(in crate::workspace) const WORKING_HEADER: f32 = 44.;

/// What the Working list says where its path filter matches nothing, as
/// the Tags list says "No tags match this filter".
pub(crate) const WORKING_NO_MATCH: &str = "No files match this filter";
/// [`WORKING_NO_MATCH`] where it would wrap, as the commit's changed files
/// say it: three lines at 18 pt in a half tile left no room for Clear
/// filter below them.
pub(crate) const WORKING_NO_MATCH_SHORT: &str = "No matches";
/// The no-match state's action, which empties the filter.
pub(in crate::workspace) const CLEAR_FILTER: &str = "Clear filter";

/// What follows core's refusal of a write whose repository is no longer the
/// one at its path ("… Git now finds the repository at …. Git was not
/// started."): the window reads the repository again
/// ([`GitTurtle::read_after_write`]), so the person need not find Refresh.
/// It says what is true once that read lands, a frame or two later, since
/// the banner stays until dismissed: "…, and the tab reads the repository
/// again." stayed long after the read had finished.
pub(crate) const REFUSED_READ_AGAIN: &str =
    "Nothing was written; the tab now shows the repository found there.";

/// How the Working Changes inspector's rows fit its height, chosen before
/// layout from the inspector's measured height and the heights its rows
/// would take, so no row is cut and no frame shows one form and then the
/// other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::workspace) struct WorkingFit {
    /// The filter, the selection controls and the Changes header give way
    /// to one row: the filter beside Actions (and Refresh, where the filter
    /// keeps its room beside it), the selection controls moving into the
    /// Actions menu, so the file list keeps its floor.
    pub(in crate::workspace) tight: bool,
    /// The composer keeps its pinned heading; in the tightest inspector it
    /// leaves, its branch staying in the commit action's tooltip and the
    /// action bar, its count in the Staged heading and the commit action.
    pub(in crate::workspace) heading: bool,
}

/// The heights the composer's rows take, snapped to device pixels as layout
/// snaps them, from which its least height (`least`), its preferred height,
/// its Description section's field (`description_field`) and its drawn
/// height (`content`) are predicted before layout.
pub(in crate::workspace) struct ComposerMetrics {
    /// The composer's top border.
    pub(in crate::workspace) border: Pixels,
    /// The padding above the heading row (or, without it, above the fields)
    /// and below the commit action.
    pub(in crate::workspace) padding: Pixels,
    /// Whether the pinned heading is drawn (`WorkingFit::heading`).
    pub(in crate::workspace) heading: bool,
    /// The heading's line beside its 16 px icon and the staged count's
    /// badge; nothing where the heading has left.
    pub(in crate::workspace) heading_row: Pixels,
    /// The gap between the fields' rows, which also leads them below the
    /// heading and ends them above the commit action, so its rows and the
    /// action keep one rhythm: a short composer's scaled 4 px, a taller one's
    /// 0.5 rem.
    pub(in crate::workspace) gap: Pixels,
    /// A taller composer's branch line with the gap below it; nothing in a
    /// short one.
    pub(in crate::workspace) branch: Pixels,
    /// A label's line: "Title", "Description".
    pub(in crate::workspace) label: Pixels,
    /// The title's one-line field.
    pub(in crate::workspace) field: Pixels,
    /// The commit action.
    pub(in crate::workspace) action: Pixels,
    /// A small line's height: the hint's and a guidance note's.
    pub(in crate::workspace) small: Pixels,
    /// A line of the description at its 12 px, whole device pixels or a
    /// little more, so a field of whole lines never cuts its last.
    pub(in crate::workspace) text: Pixels,
}

impl ComposerMetrics {
    pub(in crate::workspace) fn new(short: bool, heading: bool, window: &Window) -> Self {
        let rem = window.rem_size();
        let snap = |length: Pixels| window.pixel_snap(length);
        let line = |size: Pixels| snap(window.text_style().line_height.to_pixels(size.into(), rem));
        let heading_row = if heading {
            line(crate::appearance::ui_text(13.))
                .max(px(16.))
                .max(snap(rem * 0.125) * 2. + line(crate::appearance::ui_text(10.)))
        } else {
            // Without it the fields lead with the composer's own padding.
            px(0.)
        };
        // The fields keep this gap from the heading, between themselves and
        // above the commit action: a scaled 4 px in a short composer, 0.5 rem
        // in a taller one, whose fields lead with the branch line.
        let gap = snap(if short {
            crate::appearance::ui_size(4.)
        } else {
            rem * 0.5
        });
        let branch = if short {
            px(0.)
        } else {
            line(crate::appearance::ui_text(11.)).max(px(13.)) + gap
        };
        Self {
            border: snap(px(1.)),
            padding: snap(rem * if short { 0.5 } else { 0.75 }),
            heading,
            heading_row,
            gap,
            branch,
            label: line(crate::appearance::ui_text(11.)),
            field: snap(rem * 2.),
            action: snap(crate::appearance::ui_size(36.)),
            small: line(crate::appearance::ui_text(10.)),
            text: {
                let scale = window.scale_factor();
                let text = window
                    .text_style()
                    .line_height
                    .to_pixels(crate::appearance::ui_text(12.).into(), rem);
                px((f32::from(text) * scale).ceil() / scale)
            },
        }
    }

    /// The composer drawn with its rows whole and nothing more: its chrome,
    /// the fields' `rows` (`GitTurtle::composer_rows`) and the description's
    /// `field`, or, without one, as where an operation's banner stands in
    /// the composer's place, those rows less the Description section's own
    /// (`GitTurtle::description_section`): the section never leaves for
    /// room.
    pub(in crate::workspace) fn content(
        &self,
        rows: Pixels,
        section: Pixels,
        field: Option<f32>,
    ) -> Pixels {
        self.chrome() + field.map_or(rows - section, |field| rows + px(field))
    }

    /// The scrolling fields' box in a composer `height` tall: what its
    /// border, the pinned heading and the commit action leave.
    pub(in crate::workspace) fn fields_box(&self, height: Pixels) -> Pixels {
        height - self.chrome()
    }

    /// The fields' rows through the title's field, with the padding that
    /// leads them: the gap below the heading, or without it the composer's
    /// padding.
    pub(in crate::workspace) fn title_rows(&self) -> Pixels {
        let lead = if self.heading { self.gap } else { self.padding };
        lead + self.branch + self.label + self.gap + self.field
    }

    /// What the composer takes beside its scrolling fields: its border, the
    /// pinned heading and the commit action.
    pub(in crate::workspace) fn chrome(&self) -> Pixels {
        self.above_fields() + self.action + self.padding
    }

    /// What lies above the composer's fields: its border and the heading.
    pub(in crate::workspace) fn above_fields(&self) -> Pixels {
        let heading = if self.heading {
            self.padding + self.heading_row
        } else {
            px(0.)
        };
        self.border + heading
    }

    /// The description's least field: one line inside its 8 px above and
    /// below.
    pub(in crate::workspace) fn description_least(&self) -> Pixels {
        px(16.) + self.text
    }

    /// The composer's least height: drawn with its rows whole and one line
    /// of its description, whose label and wrapped hint count with it, for
    /// fields' `rows` (`GitTurtle::composer_rows`) and a Description section
    /// of `section`. The list/composer body keeps it beside the file list's
    /// floor (`working_list_floor`) where it can, so the controls above the
    /// list give way first, then the composer's heading (`WorkingFit`), and
    /// only then do the list and the composer scroll together, below the
    /// same height (`GitTurtle::render_working_body`), so no form keeps the
    /// heading and scrolls. Counted without the description, it let the
    /// heading scroll with the composer at 13 pt in a 461 × 490 window.
    pub(in crate::workspace) fn least(&self, rows: Pixels, section: Pixels) -> Pixels {
        self.content(rows, section, Some(f32::from(self.description_least())))
    }

    /// The description's field in a composer `height` tall whose fields'
    /// other rows take `rows` (`GitTurtle::composer_rows`): `preferred`
    /// where it fits, else the whole lines that fit, so its Description
    /// section is whole. `None` where not even one line fits: the section
    /// never leaves for room, so the list gives up rows down to its floor,
    /// and where that is not enough the list and the composer scroll
    /// together (`GitTurtle::render_working_body`), rather than show the
    /// section's label cut at the commit action or a field drawn past it.
    pub(in crate::workspace) fn description_field(
        &self,
        height: Pixels,
        rows: Pixels,
        preferred: f32,
        window: &Window,
    ) -> Option<f32> {
        let room = self.fields_box(height) - rows;
        if room >= px(preferred) {
            return Some(preferred);
        }
        // The room is a sum of device-pixel lengths, which at a fractional
        // scale such as 1.2 can come to a hair less than the whole lines it
        // holds: counted with no slack, a composer exactly its least height
        // kept no line (`least`), and the body scrolled where one line fit.
        let lines = ((room - px(16.) + px(0.01)) / self.text).floor();
        let field = px(16.) + self.text * lines;
        (lines >= 1.).then(|| f32::from(window.pixel_snap(field).min(room)))
    }
}

/// Where the composer's stops below the title begin among its fields' rows,
/// from the fields' top, but for the description's field
/// (`GitTurtle::composer_rows`): what a change of those rows moves each
/// stop by is known before layout (`GitTurtle::render_working_body`).
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::workspace) struct ComposerStops {
    /// The Description section, below the title's rows and any note.
    pub(in crate::workspace) description: Pixels,
    /// The draft-save note and Retry, below the Description section.
    pub(in crate::workspace) retry: Pixels,
    /// Set your commit identity, below the draft-save note and Retry.
    pub(in crate::workspace) identity: Pixels,
}

/// How many of the file list's rows it keeps whole whatever else gives way:
/// those through its first file row, so the shortest list shows a file and
/// not only the headings above it (Staged, Unstaged while nothing is staged,
/// and a directory's label when grouped). A list without files keeps one.
pub(in crate::workspace) fn working_floor_rows(rows: &[WorkingRow]) -> usize {
    rows.iter()
        .take(4)
        .position(|row| matches!(row, WorkingRow::File(..)))
        .map_or(1, |index| index + 1)
}

/// The composer's fields: a scroll view that reports to assistive
/// technology only what it shows, where they scroll on their own. Where the
/// list and the composer scroll together (`scrolls`), they scroll nothing,
/// and the body is the scroll view that reports what it shows
/// (`GitTurtle::render_working_body`): reported there too, the fields were
/// a second scroll view around the composer's stops.
pub(in crate::workspace) fn composer_fields(scrolls: bool, fields: impl IntoElement) -> AnyElement {
    if scrolls {
        fields.into_any_element()
    } else {
        native_accessibility::clips_children(fields).into_any_element()
    }
}

/// The file list's least height: `rows` whole rows inside its border.
pub(in crate::workspace) fn working_list_floor(
    rows: usize,
    density: crate::appearance::Density,
    window: &Window,
) -> f32 {
    f32::from(
        window.pixel_snap(px(density.file_row_height())) * rows as f32
            + window.pixel_snap(px(1.)) * 2.,
    )
}

/// The width the file list's no-match state has in an inspector `width`
/// wide, as layout draws it: the inspector on its nearest device pixel, as
/// it stands at the window's edge (a pinned inspector's width is reckoned
/// before layout, between two); the list 1 px in from its divider; and the
/// rows' text inset inside the list's border; the margin, the border and
/// the inset each on its whole device pixel, halves toward zero. Taken raw,
/// they made the room up to a device pixel narrower than drawn, at scale
/// 1.2 by the margin and the 0.75 rem inset, at scale 2 by the pinned
/// width (178.38 px for a state drawn 178.5 px wide at 18 pt), so Clear
/// filter took its icon in a list that held its label.
pub(in crate::workspace) fn working_no_match_room(width: Pixels, window: &Window) -> Pixels {
    crate::image_compare::on_device_pixel(width, window)
        - window.pixel_snap(px(1.)) * 3.
        - window.pixel_snap(window.rem_size() * 0.75) * 2.
}

/// The fades over the file list at its floor in the short body, where the
/// list and the composer scroll together and the list keeps whole rows
/// through its first file under its own scroll, `scroll`: at each edge its
/// rows continue past, a band as wide as the list, opaque at the edge in the
/// panel the rows lie on and clear inward, `tags::EDGE_FADE` scaled and at
/// most a quarter of the list, as the shared cue's fades (`tags::ScrollCue`),
/// none at an end the list is scrolled to and none where its rows fit. The
/// body's track is the cue beside it, so the list draws no scrollbar of its
/// own; with neither, its rows past the floor once scrolled into view with
/// nothing to say they were there. Read as the frame paints, after the list
/// has laid out and clamped its offset, it follows a scroll, a resize or
/// rows that arrive in the frame that draws them; drawn over the rows and
/// inside the list's edge, it catches no pointer and lies over neither the
/// list's ring nor a row control's: a fade whose band reaches the ring of
/// the row control holding focus (`controls`), a file's Stage or a
/// heading's Stage all at the floor's edge, ends where that ring begins, as
/// the shared cue's do (`tags::fade_reach`), and returns whole in the frame
/// focus leaves. The foot's fade once lay 3 px over a focused Unstage's
/// ring at 18 pt in a 640 × 680 window.
pub(in crate::workspace) fn floor_fades(
    scroll: UniformListScrollHandle,
    controls: RowControls,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, window, cx| {
            let scroll = scroll.0.borrow().base_handle.clone();
            let list = scroll.bounds();
            let reach = scroll.max_offset().y;
            if reach <= Pixels::ZERO {
                return;
            }
            let fade = appearance::ui_size(crate::tags::EDGE_FADE).min(list.size.height / 4.);
            let ring = controls
                .focused()
                .map(|control| control.dilate(appearance::button_ring_room(cx)));
            let (top_fade, bottom_fade) = crate::tags::fade_reach(list, fade, ring);
            // Half a pixel either way is an end, as for the shared cue.
            let slack = px(0.5);
            let scrolled = -scroll.offset().y;
            let surface: Hsla = rgb(palette(cx).panel).into();
            let band = |angle: f32| {
                linear_gradient(
                    angle,
                    linear_color_stop(surface.opacity(0.), 0.),
                    linear_color_stop(surface, 1.),
                )
            };
            if scrolled > slack && top_fade > Pixels::ZERO {
                let top = Bounds::new(list.origin, size(list.size.width, top_fade));
                window.paint_quad(fill(top, band(0.)));
            }
            if scrolled < reach - slack && bottom_fade > Pixels::ZERO {
                let bottom = Bounds::new(
                    point(list.left(), list.bottom() - bottom_fade),
                    size(list.size.width, bottom_fade),
                );
                window.paint_quad(fill(bottom, band(180.)));
            }
        },
    )
    .absolute()
    .size_full()
}

/// Whether the row control holding focus is out of the frame's drawn rows
/// while its ring would show: the person's own scrolling can take it there,
/// and no key does. Read as the frame paints, after its rows were prepainted.
fn held_control_undrawn(
    controls: &RowControls,
    ring: &crate::focus_ring::FocusRing,
    window: &Window,
) -> bool {
    controls.focused().is_none()
        && controls
            .held_handle(window)
            .is_some_and(|focus| ring.shows(&focus))
}

/// The list's accent outline, on the pane's outer line, painted after the
/// body's content: over the scroll cue's thumb where the body scrolls, so the
/// thumb passes beneath a whole ring. The one code path for the list's own
/// focus and for a control the list's edge stands in for
/// ([`held_control_undrawn`]), read as the frame paints, so it comes and goes
/// in the frame the control does. The pane's own border stays neutral. It
/// adds no hitbox, and the body's viewport clips it as the body clips the
/// list.
pub(in crate::workspace) fn list_edge(
    controls: RowControls,
    ring: crate::focus_ring::FocusRing,
    list: FocusHandle,
    body: ScrollHandle,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, window, cx| {
            let Some(pane) = controls.pane() else {
                return;
            };
            if ring.shows(&list) || held_control_undrawn(&controls, &ring, window) {
                let border = window.pixel_snap(px(1.));
                let mask = ContentMask {
                    bounds: body.bounds(),
                };
                window.with_content_mask(Some(mask), |window| {
                    window.paint_quad(outline(
                        pane.dilate(border),
                        rgb(palette(cx).accent),
                        BorderStyle::Solid,
                    ));
                });
            }
        },
    )
    .absolute()
    .size_full()
}

/// The no-match line the file list draws in `room`: the whole line where it
/// fits on one line, otherwise its short form, which the whole line names.
pub(in crate::workspace) fn working_no_match_line(room: Pixels, window: &Window) -> &'static str {
    if wrapped_lines(WORKING_NO_MATCH, empty_state::line_text(), room, window) == 1 {
        WORKING_NO_MATCH
    } else {
        WORKING_NO_MATCH_SHORT
    }
}

/// The file list's least height while it says that its path filter matches
/// nothing, in an inspector `width` wide: the line, wrapped in its room, and
/// Clear filter below it, inside the state's padding and the list's border,
/// so the state is drawn whole wherever the list keeps its floor.
pub(in crate::workspace) fn working_no_match_floor(width: Pixels, window: &Window) -> f32 {
    let room = working_no_match_room(width, window);
    let line = working_no_match_line(room, window);
    let lines = wrapped_lines(line, empty_state::line_text(), room, window);
    f32::from(
        empty_state::block_height(lines, true, window)
            + appearance::ui_size(empty_state::GAP / 2.) * 2.
            + window.pixel_snap(px(1.)) * 2.,
    )
}

/// How the Working Changes inspector's rows fit its width, measured from the
/// interface font at the interface size. Where a row's labelled form fits,
/// it is drawn as before; narrower, its controls keep only their icons, with
/// their accessible names and tooltips that lead with those names, and its
/// texts leave whole rather than show a lone ellipsis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WorkingForms {
    /// Directories, Stage and Unstage as 28 px icon controls on one row,
    /// where Stage and Unstage do not fit a row of their own labelled.
    pub(crate) compact_selection: bool,
    /// The rows Directories, Stage and Unstage take: one, or two where the
    /// labelled pair wraps below Directories.
    pub(in crate::workspace) selection_rows: usize,
    /// In the tight form's one row, Refresh stays beside Actions where the
    /// filter keeps a scaled 80 px beside both; otherwise it joins the
    /// Actions menu.
    pub(in crate::workspace) toolbar_refresh: bool,
    /// The Changes header's Actions keeps only its caret, beside the icon-only
    /// Refresh, and "Refreshing…" leaves.
    pub(in crate::workspace) compact_actions: bool,
    /// The Changes header's icon, then "Changes" with its count, each whole
    /// or absent: the icon leaves first, then the label and the count
    /// together, since the Changes tab or toggle in the header above already
    /// reads the count.
    pub(in crate::workspace) header_icon: bool,
    pub(in crate::workspace) header_label: bool,
    /// The Staged and Unstaged headings, fitted together so both keep one
    /// form: Unstage all and Stage all keep only their icons first, then the
    /// leading glyph leaves, then the group's name, the glyph returning beside
    /// the count to tell the groups apart, and last the glyph again. The count
    /// stays, naming its group in its tooltip once the name has left.
    pub(in crate::workspace) section_action_label: bool,
    pub(in crate::workspace) section_icon: bool,
    pub(in crate::workspace) section_label: bool,
    /// A file row's status word, its 26 px status tile or, in its place,
    /// the tile's bare 16 px glyph, and its Stage or Unstage control, in the
    /// first of `FILE_FORMS` that keeps a short name such as "README.md"
    /// whole beside them, on every row together: the word leaves first, the
    /// tile gives way to its glyph before the control leaves, the bare
    /// glyph comes a `gap_1` from the name, and the glyph leaves last. The
    /// word joins the path's tooltip, the action the row's menu; the status
    /// stays in the tooltip and the row's accessible name.
    pub(in crate::workspace) file_status: bool,
    pub(in crate::workspace) file_tile: bool,
    pub(in crate::workspace) file_action: bool,
    pub(in crate::workspace) file_glyph: bool,
    /// The bare glyph a `gap_1` from the name rather than `gap_2`, the step
    /// before it would leave.
    pub(in crate::workspace) file_glyph_close: bool,
    /// The file's folder below its name, drawn only beside a status mark,
    /// the tile or its glyph: status outranks location, so a row never says
    /// where its file lies without saying how it changed (at 18 pt in a 461
    /// × 490 window the rows once read their names and folders alone). The
    /// folder lies beneath the name and takes none of its room, so it
    /// leaves with the glyph's last step, never after it; the path's
    /// tooltip and the row's accessible name keep it.
    pub(in crate::workspace) file_folder: bool,
    /// What the rows in the body keep at their right beyond their `px_3`
    /// inset while the body keeps the scroll cue's gutter: the gutter less
    /// that inset, since the cue's track lies over their trailing inset
    /// (`GitTurtle::render_working_inspector`); nothing otherwise.
    pub(in crate::workspace) trailing: Pixels,
    /// The short composer heading's icon, then its staged badge, leave where
    /// the heading beside them could not keep "Commit to" and the branch's
    /// first character and ellipsis, so it truncates only the branch.
    pub(in crate::workspace) heading_icon: bool,
    pub(in crate::workspace) heading_badge: bool,
    /// The title counter keeps "suggested" after its count where the line
    /// beside "Title" has room; without it the word is in its tooltip and
    /// accessible name.
    pub(in crate::workspace) counter_word: bool,
    /// The description's label keeps "· optional" after "Description" where
    /// they share the line; without it the field's accessible name keeps
    /// the word ("Commit description, optional").
    pub(in crate::workspace) description_note: bool,
    /// The commit action reads "Commit" where its label does not fit beside
    /// its icon, with that label as its accessible name and leading its
    /// tooltip.
    pub(in crate::workspace) compact_commit: bool,
    /// Its icon, which leaves where even "Commit" does not fit beside it,
    /// as beside the scroll cue's gutter at 18 pt in a 156.5 px inspector:
    /// a lone glyph is less clear than the word for a full-width primary
    /// action, so the word stays and is never cut, as the composer
    /// heading's icon leaves before its text.
    pub(in crate::workspace) commit_icon: bool,
}

impl WorkingForms {
    /// A row's inset at its right in the body: its `px_3`, and beside the
    /// scroll cue's gutter the room the track takes beyond it, so the row's
    /// content and its controls' rings end where the track begins.
    pub(in crate::workspace) fn row_end(&self, window: &Window) -> Pixels {
        row_end(
            self.trailing,
            window.rem_size() * 0.75,
            window.scale_factor(),
        )
    }
}

/// What the body's rows keep at their right beyond their `px_3`, `inset`,
/// while the body keeps the scroll cue's `gutter`, at `scale` device pixels
/// to the pixel ([`WorkingForms::trailing`]): the gutter less the inset as
/// the layout draws it, the composer's rows taking this room on their box
/// and their `px_3`, which the layout rounds to a device pixel, inside it.
/// The total is what is rounded up, so neither rounding brings a row's
/// content or a control's ring into the track: rounded alone, the room
/// with the composer's rounded inset fell short of the gutter, as at 13 pt
/// (9.25 px and 9.75), where the title's ring lay half a pixel over the
/// track, and at fractional scales such as 14 pt at 175 %.
pub(crate) fn trailing_room(gutter: Pixels, inset: Pixels, scale: f32) -> Pixels {
    if gutter <= Pixels::ZERO {
        return Pixels::ZERO;
    }
    let drawn = (inset * scale).floor() / scale;
    ((gutter - drawn) * scale).ceil().max(Pixels::ZERO) / scale
}

/// A row's whole inset at its right in the body, its `px_3`, `inset`, with
/// the `trailing` room beside the scroll cue's gutter, rounded up as a whole
/// to `scale`'s device pixels ([`trailing_room`]); just the inset otherwise.
pub(crate) fn row_end(trailing: Pixels, inset: Pixels, scale: f32) -> Pixels {
    if trailing <= Pixels::ZERO {
        return inset;
    }
    ((inset + trailing) * scale).ceil() / scale
}

/// The filter's, the title's and the description's placeholders, of which
/// each field shows as much as fits its width (`placeholder_fit`).
pub(crate) const FILTER_PLACEHOLDER: &str = "Filter working paths…";
/// The filter's placeholder where the whole one does not fit: a shorter
/// whole word reads better than a cut one ("Filte…"). The History
/// inspector's changed-file filter shortens to it too.
pub(crate) const FILTER_SHORT_PLACEHOLDER: &str = "Filter";
/// The filter's accessible name, whole whatever form its placeholder takes,
/// so a screen reader never hears only "Filter".
pub(crate) const FILTER_NAME: &str = "Filter working paths";
pub(crate) const TITLE_PLACEHOLDER: &str = "Summarize the change";
/// The title's placeholder where the whole one does not fit, rather than
/// "Summarize t…".
pub(crate) const TITLE_SHORT_PLACEHOLDER: &str = "Summarize";
/// The title's placeholder where not even "Summarize" fits, as beside the
/// short body's scroll cue at 18 pt in a 461 × 490 window (89.7 px in an
/// 88.5 px field), rather than "Summari…".
pub(crate) const TITLE_SHORTEST_PLACEHOLDER: &str = "Summary";
pub(crate) const DESCRIPTION_PLACEHOLDER: &str = "Explain why this change is needed…";

/// The composer's texts below its title, whose wrapped lines the
/// composer's rows count (`GitTurtle::composer_rows`).
pub(in crate::workspace) const LONG_TITLE_NOTE: &str =
    "A shorter title is easier to scan. This title is still valid.";
/// How long a busy spell runs before it looks busy (`GitTurtle::busy_shown`).
pub(crate) const BUSY_LOOK_DELAY: std::time::Duration = std::time::Duration::from_millis(200);
/// How long a save the person did not ask for waits, refused by the
/// preference writer's full queue, before it asks again
/// (`GitTurtle::retry_refused_save`). Asking costs one attempt to queue, so
/// it keeps asking for as long as the writer stays behind.
pub(crate) const REFUSED_SAVE_RETRY: std::time::Duration = std::time::Duration::from_millis(250);

/// The look of a busy spell: the progress label, Cancel, the tab's
/// "· working", "Refreshing…" and the disabled styling of the controls a
/// write or the reads after it make unavailable. It waits
/// [`BUSY_LOOK_DELAY`], so a write that lands with its rows sooner never
/// flashes it on controls the person did not touch. Acceptance does not
/// wait: those controls refuse at once (`write_from`, `depart_working_row`
/// and their own handlers).
#[derive(Default)]
pub(crate) struct BusyLook {
    pub(in crate::workspace) shown: bool,
    /// Shows the look once the delay passes; dropping it cancels that.
    pub(in crate::workspace) reveal: Option<Task<()>>,
}

/// The preview an LFS download was asked from, as `write_from` captures it
/// when the download starts: the file, the mode and the read generation.
pub(crate) type LfsView = (FileChange, WorkspaceMode, u64);

/// What the Diff view's place says under "Preview unavailable" when the read
/// of its diff after a partial write is dropped unanswered
/// ([`GitTurtle::end_partial_landing`]): the view goes, as for a failed read,
/// and once went with nothing said; "File preview was interrupted" repeated
/// the heading's "preview".
pub(crate) const LANDING_INTERRUPTED: &str = "The diff could not be read again. Refresh to retry.";

/// Targets' Switch's or Create's tooltip, noted under `id` for a test:
/// what it does, and on a marked tab the mark's reason after it, as a
/// refused control says why ([`WaitingTooltip`]). Both stayed available
/// there, toward a repository the tab can no longer open.
pub(in crate::workspace) fn branch_form_tooltip(
    id: &'static str,
    purpose: &'static str,
    marked: bool,
) -> SharedString {
    let tooltip = if marked {
        format!("{purpose} · {}", crate::branch_actions::UNAVAILABLE_REASON).into()
    } else {
        SharedString::new_static(purpose)
    };
    crate::views::note_control_tooltip(&id.into(), &tooltip);
    tooltip
}

mod actions;
mod menus;
mod working_view;

pub(crate) use actions::{dialog_refusal, dialog_refusing};
#[cfg(test)]
pub(in crate::workspace) use menus::GIT_ACTIONS_TEXT_BUILT;
pub(in crate::workspace) use menus::{
    ComposerBranch, Count, GIT_ACTIONS_TEXT, GitActionsInputs, GitActionsText, SyncInputs,
    action_field_label, action_inset, field_text, remote_defaults,
};
pub(crate) use menus::{
    FILTERING_ROWS, FILTERING_ROWS_REASON, MenuRow, NOT_READ_REASON, READING_WORKING_TREE,
    REFRESHING_ROWS, REFRESHING_ROWS_REASON, WorkingMenu, WorkingRowIds, action_frame,
    confirmations, display_remote_url, retained_area, working_follow, working_row_menu,
};
#[cfg(test)]
pub(crate) use menus::{TARGETS_DESTINATION, working_row_id};

#[cfg(test)]
pub(crate) use working_view::FILE_FORMS;
pub(in crate::workspace) use working_view::{
    CLEAR_FILTER_LABEL, CONFLICT_NOTE, DESCRIPTION_FIT, DRAFT_SAVE_NOTE, TITLE_FIT,
    commit_composer_height, picture_control_variant, reveal_heading, title_counter, wrapped_lines,
};

#[cfg(test)]
mod confirmation_tests;
#[cfg(test)]
mod tests;
