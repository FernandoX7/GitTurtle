//! Native linear rebase review and interrupted-operation message editing.

use crate::host::{dialog_max_height, tab_leaves};
use crate::tags::{DIALOG_FOOTER_GAP, FieldReturn, error_line, set_error_line};
use gitturtle_core::{
    InteractiveRebaseCommand, InteractiveRebasePlan, InteractiveRebaseResume, RebaseAction,
    RebaseStep, WriteCommand,
};
use gitturtle_prefs::recovery_drafts;
use gitturtle_ui::{
    ClearSearch,
    a11y::{self as native_accessibility, StaticText, static_text, text as label},
    appearance::{self, palette},
    controls::{button, refusing},
    copy_feedback, counted,
    focus_reveal::{FocusReveal, Trigger},
    scroll_cue::chain_uniform_list_wheel,
    shortcuts::key_label,
    text_layout::PhraseLine,
};
use gpui_kit::{
    component::{
        Disableable as _, WindowExt as _,
        button::Button,
        dialog::{AlertDialog, Cancel, Confirm, DialogFooter},
        input::{Enter, Escape, Input, InputEvent, InputState, Textarea, TextareaState},
        scroll::{Scrollbar, ScrollbarMode},
    },
    prelude::FluentBuilder as _,
    *,
};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};
use unicode_segmentation::UnicodeSegmentation;

pub const PREPARING: &str = "Reading rebase sequence…";

/// The planned commits' list height where the form has room for it.
pub const SEQUENCE_HEIGHT: Pixels = px(220.);

/// A planned commit's row height at the default interface size.
pub const ROW_HEIGHT: f32 = 34.;

pub type RebasePlanCallback =
    Box<dyn FnOnce(anyhow::Result<InteractiveRebasePlan>, &mut Window, &mut App)>;

/// Host boundary connecting `RebaseForm` and `MessageForm` to the owning
/// application (`AppInteractiveRebaseHost` in `crates/app` or tests).
pub trait InteractiveRebaseHost: 'static {
    fn dialog_refusal(&self, path: Option<&Path>, cx: &App) -> (bool, bool);

    fn close_rebase_dialog(&self, path: Option<&Path>, window: &mut Window, cx: &mut App);

    fn focus_ring_shows(&self, focus: &FocusHandle, cx: &App) -> bool;

    fn read_rebase_plan(
        &self,
        path: Option<&Path>,
        base: String,
        on_done: RebasePlanCallback,
        window: &mut Window,
        cx: &mut App,
    ) -> bool;

    fn confirm_rebase_start(
        &self,
        path: Option<&Path>,
        explanation: String,
        command: WriteCommand,
        window: &mut Window,
        cx: &mut App,
    ) -> bool;

    fn persist_recovery_draft(
        &self,
        key: recovery_drafts::Key,
        value: Option<String>,
        window: &mut Window,
        cx: &mut App,
    );

    fn confirm_rebase_continue(
        &self,
        path: &Path,
        explanation: String,
        command: WriteCommand,
        window: &mut Window,
        cx: &mut App,
    ) -> bool;

    fn open_rewrite_review(&self, window: &mut Window, cx: &mut App);
}

#[derive(IntoElement)]
struct RebaseDialogRefusing {
    host: Rc<dyn InteractiveRebaseHost>,
    path: Option<PathBuf>,
    build: Box<dyn FnOnce(bool, bool) -> AnyElement>,
}

impl RenderOnce for RebaseDialogRefusing {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let (refused, dimmed) = self.host.dialog_refusal(self.path.as_deref(), cx);
        (self.build)(refused, dimmed)
    }
}

fn summary(text: &str) -> String {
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

/// How tall the planned commits' list is in a body whose content overflows
/// its `view`.
fn sequence_height(view: Pixels, room: Pixels) -> Pixels {
    let rows = appearance::ui_size(ROW_HEIGHT) * 2. + px(2.);
    SEQUENCE_HEIGHT.min(view - room * 2.).max(rows)
}

/// What the form's layout decides in the frame that draws it ([`Fitted`]).
#[derive(Clone)]
pub struct Fit {
    pub sequence: Rc<Cell<Pixels>>,
    pub reveal: Rc<Cell<bool>>,
    content: Rc<Cell<Option<LayoutId>>>,
    list: Rc<Cell<Option<LayoutId>>>,
    last: Rc<RefCell<Option<Room>>>,
}

#[derive(Clone, PartialEq)]
struct Room {
    viewport: Size<Pixels>,
    text: Pixels,
    changed_base: bool,
    issue: Option<String>,
    error: Option<String>,
}

impl Default for Fit {
    fn default() -> Self {
        Self {
            sequence: Rc::new(Cell::new(SEQUENCE_HEIGHT)),
            reveal: Rc::default(),
            content: Rc::default(),
            list: Rc::default(),
            last: Rc::default(),
        }
    }
}

impl Fit {
    fn start(&self, room: Room) -> Pixels {
        if self.last.replace(Some(room.clone())).as_ref() != Some(&room) {
            self.sequence.set(SEQUENCE_HEIGHT);
        }
        self.sequence.get()
    }
}

struct Fitted {
    form: WeakEntity<RebaseForm>,
    fit: Fit,
    element: Option<AnyElement>,
    sequence: Pixels,
    room: Pixels,
}

impl IntoElement for Fitted {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Fitted {
    type RequestLayoutState = ();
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
        let element = self.element.as_mut().expect("the form is built once");
        (element.request_layout(window, cx), ())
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
        let mut element = self.element.take()?;
        let view = bounds.size.height;
        let mut again = false;
        if let (Some(content), Some(_)) = (self.fit.content.get(), self.fit.list.get()) {
            let content = window.layout_bounds(content).size.height + self.room;
            if content - view > px(0.005) {
                let height = sequence_height(view, self.room);
                self.fit.sequence.set(height);
                if height != self.sequence
                    && let Some(form) = self.form.upgrade()
                {
                    let form = form.update(cx, |form, cx| form.content(height, window, cx));
                    element = div()
                        .w(bounds.size.width)
                        .h(bounds.size.height)
                        .flex()
                        .flex_col()
                        .child(form)
                        .into_any_element();
                    element.layout_as_root(bounds.size.map(AvailableSpace::Definite), window, cx);
                    again = true;
                }
            } else if self.sequence != SEQUENCE_HEIGHT {
                self.fit.sequence.set(SEQUENCE_HEIGHT);
                window.defer(cx, |window, _| window.refresh());
            }
        }
        if self.fit.reveal.take() {
            self.reveal(view, window, cx);
        }
        if again {
            element.prepaint_at(bounds.origin, window, cx);
        } else {
            element.prepaint(window, cx);
        }
        Some(element)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        element: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(element) = element {
            element.paint(window, cx);
        }
    }
}

impl Fitted {
    fn reveal(&self, view: Pixels, window: &mut Window, cx: &App) {
        let Some(form) = self.form.upgrade() else {
            return;
        };
        let form = form.read(cx);
        let (Some(content), Some(list)) = (self.fit.content.get(), self.fit.list.get()) else {
            return;
        };
        if !form.focus.is_focused(window) {
            return;
        }
        let (content, list) = (window.layout_bounds(content), window.layout_bounds(list));
        let room = self.room;
        let top = list.top() - content.top() - room;
        let bottom = list.bottom() - content.top() + room;
        let reach = (content.size.height + room - view).max(Pixels::ZERO);
        let scroll = form.body.scroll();
        let offset = scroll.offset();
        let shown = -offset.y.clamp(-reach, Pixels::ZERO);
        let start = if bottom - top > view || top < shown {
            top
        } else if bottom > shown + view {
            bottom - view
        } else {
            shown
        };
        scroll.set_offset(point(offset.x, -start.clamp(Pixels::ZERO, reach)));
    }
}

struct Marked {
    mark: Rc<Cell<Option<LayoutId>>>,
    child: AnyElement,
}

fn marked(mark: &Rc<Cell<Option<LayoutId>>>, child: impl IntoElement) -> Marked {
    Marked {
        mark: mark.clone(),
        child: child.into_any_element(),
    }
}

impl IntoElement for Marked {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Marked {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        let layout = self.child.request_layout(window, cx);
        self.mark.set(Some(layout));
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

pub const ACTIONS: [RebaseAction; 6] = [
    RebaseAction::Pick,
    RebaseAction::Reword,
    RebaseAction::Edit,
    RebaseAction::Squash,
    RebaseAction::Fixup,
    RebaseAction::Drop,
];

gpui::actions!(interactive_rebase, [MoveCommitUp, MoveCommitDown]);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("alt-up", MoveCommitUp, Some("RebaseSequence")),
        KeyBinding::new("alt-down", MoveCommitDown, Some("RebaseSequence")),
        KeyBinding::new(
            "enter",
            gpui_kit::NoAction,
            Some(crate::rewrite_review::SERIES_CONTEXT),
        ),
    ]);
}

/// What the sequence's keys do, in the " · "-separated phrases [`keyboard_help`] draws.
pub fn keyboard_help_text() -> String {
    format!(
        "↑/↓ select · Drag or {} / {} reorder · P/R/E/S/F/D choose an action. Edit pauses to amend or \
         split; Squash combines messages; Fixup keeps the preceding message. Drop removes the \
         commit's changes.",
        key_label("alt-up"),
        key_label("alt-down")
    )
}

/// The sequence's keyboard help, laid out by phrase.
pub fn keyboard_help() -> StaticText<Stateful<Div>> {
    let text = keyboard_help_text();
    let escape = text
        .split(" · ")
        .find(|clause| clause.starts_with("Escape"))
        .unwrap_or_default()
        .to_owned();
    static_text(
        div()
            .debug_selector(move || format!("dialog-help-escape: {escape}"))
            .child(PhraseLine::new("rebase-keyboard-help", text.clone()))
            .id("rebase-keyboard-help"),
        text,
    )
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub load: Option<Bounds<Pixels>>,
    pub list: Option<Bounds<Pixels>>,
    pub first: Option<Bounds<Pixels>>,
    pub viewport: Bounds<Pixels>,
    pub offset: Pixels,
    pub on_sequence: bool,
}

#[cfg(any(test, feature = "test-support"))]
impl Frame {
    pub fn load_in_content(&self) -> Option<Bounds<Pixels>> {
        self.load.map(|load| load - point(px(0.), self.offset))
    }
}

#[derive(Clone, Debug)]
struct DraggedRebaseStep {
    form: EntityId,
    index: usize,
    oid: String,
    label: SharedString,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RebaseDropTarget {
    pub source: usize,
    pub slot: usize,
}

impl RebaseDropTarget {
    fn is_noop(self) -> bool {
        self.slot == self.source || self.slot == self.source + 1
    }
}

struct DragRebaseStepPreview {
    label: SharedString,
    reduced_motion: bool,
}

impl Render for DragRebaseStepPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        div()
            .debug_selector(|| "rebase-drag-preview".into())
            .max_w(appearance::ui_size(360.))
            .px_2p5()
            .py_1()
            .rounded(px(7.))
            .bg(rgb(p.raised()))
            .border_1()
            .border_color(rgb(p.accent))
            .text_size(appearance::ui_text(12.))
            .text_color(rgb(p.text))
            .overflow_hidden()
            .truncate()
            .when(!self.reduced_motion, |el| el.opacity(0.92))
            .child(self.label.clone())
    }
}

fn short_rebase_oid(oid: &str) -> String {
    oid.chars().take(10).collect()
}

/// Computes the candidate sequence and destination index for moving `from` to
/// insertion `slot` (`0..=steps.len()`), or `None` when the move is a no-op or
/// out of range.
pub fn reordered_steps(
    steps: &[RebaseStep],
    from: usize,
    slot: usize,
) -> Option<(Vec<RebaseStep>, usize)> {
    if from >= steps.len() || slot > steps.len() || slot == from || slot == from + 1 {
        return None;
    }
    let mut next = steps.to_vec();
    let moved = next.remove(from);
    let dest = if slot > from { slot - 1 } else { slot };
    next.insert(dest, moved);
    Some((next, dest))
}

pub struct RebaseForm {
    host: Rc<dyn InteractiveRebaseHost>,
    pub path: Option<PathBuf>,
    pub base: Entity<InputState>,
    pub plan: Option<InteractiveRebasePlan>,
    pub steps: Vec<RebaseStep>,
    pub selected: usize,
    pub drag_target: Option<RebaseDropTarget>,
    pub focus: FocusHandle,
    pub scroll: UniformListScrollHandle,
    pub rest: Rc<Cell<Pixels>>,
    pub body: FocusReveal,
    pub fit: Fit,
    pub acknowledged: bool,
    pub pending: bool,
    pub closed: bool,
    pub error: Option<String>,
    field_return: FieldReturn,
    #[cfg(any(test, feature = "test-support"))]
    pub painted: Rc<RefCell<Vec<Frame>>>,
    #[cfg(any(test, feature = "test-support"))]
    pub drawing: Rc<RefCell<Frame>>,
}

impl RebaseForm {
    pub fn new(
        host: Rc<dyn InteractiveRebaseHost>,
        path: Option<PathBuf>,
        base: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            host,
            path,
            base: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(base)
                    .placeholder("Branch, tag, commit, or HEAD~3")
            }),
            plan: None,
            steps: Vec::new(),
            selected: 0,
            drag_target: None,
            focus: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
            rest: Rc::default(),
            body: FocusReveal::new(Trigger::Keyboard),
            fit: Fit::default(),
            acknowledged: false,
            pending: false,
            closed: false,
            error: None,
            field_return: FieldReturn::default(),
            #[cfg(any(test, feature = "test-support"))]
            painted: Default::default(),
            #[cfg(any(test, feature = "test-support"))]
            drawing: Default::default(),
        }
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed {
            return;
        }
        self.drag_target = None;
        if cx.has_active_drag() {
            cx.stop_active_drag(window);
        }
        self.closed = true;
        self.pending = false;
        self.host
            .close_rebase_dialog(self.path.as_deref(), window, cx);
    }

    pub fn cancel_or_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cx.has_active_drag() {
            cx.stop_active_drag(window);
            self.drag_target = None;
            cx.notify();
            return;
        }
        self.close(window, cx);
    }

    pub fn first_focus(&self, cx: &App) -> FocusHandle {
        if self.steps.is_empty() {
            self.base.read(cx).focus_handle(cx)
        } else {
            self.focus.clone()
        }
    }

    fn refusal(&self, cx: &App) -> (bool, bool) {
        self.host.dialog_refusal(self.path.as_deref(), cx)
    }

    fn confirm_in_field(&mut self, confirm: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.base.read(cx).focus_handle(cx);
        if !self.field_return.take() || confirm.secondary || !field.is_focused(window) {
            cx.propagate();
            return;
        }
        self.load(window, cx);
    }

    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending || self.closed || self.refusal(cx).0 {
            return;
        }
        let base = self.base.read(cx).value().trim().to_owned();
        let form = cx.entity().downgrade();
        let path = self.path.clone();
        self.error = None;
        let on_done: RebasePlanCallback = Box::new(move |result, window, cx| {
            let _ = form.update(cx, |form, cx| {
                if form.closed {
                    return;
                }
                form.pending = false;
                match result {
                    Ok(plan) => {
                        form.steps = plan.steps();
                        form.plan = Some(plan);
                        form.selected = 0;
                        form.drag_target = None;
                        form.acknowledged = false;
                        form.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        form.body.reveal_next_focus();
                        form.fit.reveal.set(true);
                        form.focus.focus(window, cx);
                    }
                    Err(error) => {
                        set_error_line(&mut form.error, format!("{error:#}"), window, cx);
                    }
                }
                cx.notify();
            });
        });
        self.pending = self
            .host
            .read_rebase_plan(path.as_deref(), base, on_done, window, cx);
        if !self.pending {
            set_error_line(
                &mut self.error,
                "The repository changed or another operation is busy. Reopen this review after it finishes.",
                window,
                cx,
            );
        }
        cx.notify();
    }

    pub fn choose(&mut self, action: RebaseAction, cx: &mut Context<Self>) {
        if !self.pending
            && let Some(step) = self.steps.get_mut(self.selected)
        {
            step.action = action;
            self.drag_target = None;
            self.error = None;
            cx.notify();
        }
    }

    fn move_selected(&mut self, upwards: bool, cx: &mut Context<Self>) {
        if self.pending || self.steps.is_empty() {
            return;
        }
        let next = if upwards {
            self.selected.saturating_sub(1)
        } else {
            (self.selected + 1).min(self.steps.len() - 1)
        };
        self.steps.swap(self.selected, next);
        self.selected = next;
        self.drag_target = None;
        self.scroll.scroll_to_item(next, ScrollStrategy::Center);
        self.error = None;
        cx.notify();
    }

    fn drop_slot_for_y(
        &self,
        pointer_y: Pixels,
        list_bounds: Bounds<Pixels>,
        offset_y: Pixels,
        row_height: f32,
    ) -> usize {
        let content_y = f32::from(pointer_y - list_bounds.origin.y - offset_y);
        ((content_y / row_height) + 0.5)
            .floor()
            .clamp(0.0, self.steps.len() as f32) as usize
    }

    fn measured_row_height(&self, window: &Window) -> f32 {
        let fallback = f32::from(window.pixel_snap(appearance::ui_size(ROW_HEIGHT)));
        let count = self.steps.len();
        let measured = if count > 0 {
            self.scroll
                .0
                .borrow()
                .last_item_size
                .map(|size| f32::from(size.contents.height) / count as f32)
                .filter(|height| *height >= 1.0)
        } else {
            None
        };
        measured.unwrap_or(fallback).max(1.0)
    }

    fn update_drag_move(
        &mut self,
        event: &DragMoveEvent<DraggedRebaseStep>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let drag = event.drag(cx);
        let drag_index = drag.index;
        if drag.form != cx.entity_id()
            || self.pending
            || self.closed
            || self.steps.len() < 2
            || self
                .steps
                .get(drag_index)
                .is_none_or(|step| step.oid != drag.oid)
        {
            return;
        }
        let pointer = event.event.position;
        if !event.bounds.contains(&pointer) {
            if self.drag_target.take().is_some() {
                cx.notify();
            }
            return;
        }
        cx.set_active_drag_cursor_style(CursorStyle::ClosedHand, window);
        let row_height = self.measured_row_height(window);
        let (list_bounds, offset_y, scrolled) = {
            let state = self.scroll.0.borrow();
            let list_bounds = if state.base_handle.bounds().size.height > px(0.) {
                state.base_handle.bounds()
            } else {
                event.bounds
            };
            let reach = state
                .last_item_size
                .map(|size| (size.contents.height - size.item.height).max(Pixels::ZERO))
                .unwrap_or_else(|| state.base_handle.max_offset().y.max(Pixels::ZERO));
            let mut offset = state.base_handle.offset();
            let mut scrolled = false;
            if reach > Pixels::ZERO {
                let edge = px(row_height).min(list_bounds.size.height * 0.25);
                let step = if cx.reduce_motion() {
                    px(row_height * 0.5)
                } else {
                    px(row_height * 0.35)
                };
                let top_dist = pointer.y - list_bounds.origin.y;
                let bottom_dist = list_bounds.bottom() - pointer.y;
                let next_y = if top_dist < edge && offset.y < Pixels::ZERO {
                    (offset.y + step).min(Pixels::ZERO)
                } else if bottom_dist < edge && offset.y > -reach {
                    (offset.y - step).max(-reach)
                } else {
                    offset.y
                };
                if next_y != offset.y {
                    offset.y = next_y;
                    state.base_handle.set_offset(offset);
                    self.rest.set(next_y);
                    scrolled = true;
                }
            }
            (list_bounds, offset.y, scrolled)
        };
        let slot = self.drop_slot_for_y(pointer.y, list_bounds, offset_y, row_height);
        let next = RebaseDropTarget {
            source: drag_index,
            slot,
        };
        if self.drag_target != Some(next) || scrolled {
            self.drag_target = Some(next);
            cx.notify();
        }
    }

    fn finish_drag_drop(
        &mut self,
        drag: &DraggedRebaseStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self.drag_target.take();
        if drag.form != cx.entity_id()
            || self.pending
            || self.closed
            || self
                .steps
                .get(drag.index)
                .is_none_or(|step| step.oid != drag.oid)
        {
            cx.notify();
            return;
        }
        let slot = target
            .filter(|target| target.source == drag.index)
            .map(|target| target.slot)
            .or_else(|| {
                let pointer = window.mouse_position();
                let (list_bounds, offset_y) = {
                    let state = self.scroll.0.borrow();
                    (state.base_handle.bounds(), state.base_handle.offset().y)
                };
                if list_bounds.size.height > px(0.) && list_bounds.contains(&pointer) {
                    let row_height = self.measured_row_height(window);
                    Some(self.drop_slot_for_y(pointer.y, list_bounds, offset_y, row_height))
                } else {
                    None
                }
            });
        let Some(slot) = slot else {
            cx.notify();
            return;
        };
        self.reorder_step(drag.index, slot, window, cx);
    }

    fn reorder_step(
        &mut self,
        from: usize,
        slot: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drag_target = None;
        if self.pending || self.closed {
            cx.notify();
            return;
        }
        let Some((candidate, dest)) = reordered_steps(&self.steps, from, slot) else {
            cx.notify();
            return;
        };
        if let Some(plan) = &self.plan
            && let Err(error) = plan.validate_steps(&candidate)
        {
            set_error_line(&mut self.error, error.to_string(), window, cx);
            cx.notify();
            return;
        }
        self.steps = candidate;
        self.selected = dest;
        self.error = None;
        self.scroll.scroll_to_item(dest, ScrollStrategy::Center);
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed || self.refusal(cx).0 {
            return;
        }
        let Some(plan) = self.plan.clone() else {
            set_error_line(
                &mut self.error,
                "Load and review the affected commits first.",
                window,
                cx,
            );
            cx.notify();
            return;
        };
        if let Err(error) = plan.validate_steps(&self.steps) {
            set_error_line(&mut self.error, error.to_string(), window, cx);
            cx.notify();
            return;
        }
        if self.base.read(cx).value().trim() != plan.base_revision {
            set_error_line(
                &mut self.error,
                "The base field changed. Load commits again before reviewing.",
                window,
                cx,
            );
            cx.notify();
            return;
        }
        if !plan.known_published_refs.is_empty() && !self.acknowledged {
            set_error_line(
                &mut self.error,
                "Acknowledge the remote-tracking warning before continuing.",
                window,
                cx,
            );
            cx.notify();
            return;
        }
        let sequence = self
            .steps
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let subject = plan
                    .commits
                    .iter()
                    .find(|commit| commit.oid == step.oid)
                    .map_or("", |commit| commit.subject.as_str());
                format!(
                    "{}. {} {} · {}",
                    index + 1,
                    step.action.label(),
                    &step.oid[..10],
                    subject
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let explanation = format!(
            "Rewrite {} from base {} ({}).\n\n{}\n\nThe sequence runs from top to bottom. Reword and Squash pause for native message review. Conflicts pause in Working Changes. Git preserves its configured hooks, identity and signing. A clean tracked working tree is required; no automatic stash is made.\n\n{}",
            plan.branch,
            plan.base_revision,
            &plan.base[..10],
            sequence,
            if plan.known_published_refs.is_empty() {
                "No locally known remote-tracking reference contains these commits. This does not prove they were never published. Nothing is pushed."
            } else {
                "You acknowledged rewriting commits contained in remote-tracking references. Other people may depend on their original IDs. Nothing is pushed; ordinary Push remains non-force."
            }
        );
        let command = WriteCommand::InteractiveRebase(Arc::new(InteractiveRebaseCommand::Start {
            plan,
            steps: self.steps.clone(),
            acknowledge_published: self.acknowledged,
        }));
        if self
            .host
            .confirm_rebase_start(self.path.as_deref(), explanation, command, window, cx)
        {
            self.closed = true;
        }
    }

    fn row(&self, index: usize, visible_end: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let step = &self.steps[index];
        let raw_subject = self
            .plan
            .as_ref()
            .and_then(|plan| plan.commits.iter().find(|commit| commit.oid == step.oid))
            .map_or("", |commit| commit.subject.as_str());
        let subject = summary(&gitturtle_core::strip_bidi_controls(raw_subject));
        let text = format!(
            "{} · {} · {} · {}",
            index + 1,
            step.action.label(),
            short_rebase_oid(&step.oid),
            subject
        );
        let drag_label: SharedString = format!("{} · {}", step.action.label(), subject).into();
        let drag_target = self.drag_target.filter(|_| cx.has_active_drag());
        let is_dragged = drag_target.is_some_and(|target| target.source == index);
        let indicator_top =
            drag_target.is_some_and(|target| !target.is_noop() && target.slot == index);
        let indicator_bottom = drag_target.is_some_and(|target| {
            !target.is_noop() && target.slot == index + 1 && index + 1 == visible_end
        });
        let can_drag = !self.pending && self.steps.len() >= 2;
        let form_id = cx.entity_id();
        let drag_oid = step.oid.clone();
        let row = div()
            .id(("rebase-commit", index))
            .debug_selector(move || format!("rebase-commit-{index}"))
            .role(Role::ListBoxOption)
            .aria_selected(self.selected == index)
            .when(self.selected == index, |row| row.aria_active_descendant())
            .aria_label(text.clone())
            .relative()
            .w_full()
            .min_w_0()
            .h(appearance::ui_size(ROW_HEIGHT))
            .px_2()
            .flex()
            .items_center()
            .text_size(appearance::ui_text(12.))
            .bg(rgb(if self.selected == index {
                p.selected
            } else {
                p.panel
            }))
            .text_color(rgb(if step.action == RebaseAction::Drop {
                p.muted
            } else {
                p.text
            }))
            .when(is_dragged, |row| row.opacity(0.45))
            .when(can_drag, |row| {
                let row = if drag_target.is_some() {
                    row.cursor_grabbing()
                } else {
                    row.cursor_grab()
                };
                row.on_drag(
                    DraggedRebaseStep {
                        form: form_id,
                        index,
                        oid: drag_oid,
                        label: drag_label,
                    },
                    |drag, _, _, cx| {
                        let reduced_motion = cx.reduce_motion();
                        cx.new(|_| DragRebaseStepPreview {
                            label: drag.label.clone(),
                            reduced_motion,
                        })
                    },
                )
            })
            .when(indicator_top, |row| {
                row.child(
                    div()
                        .debug_selector(|| "rebase-drop-indicator".into())
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(2.))
                        .bg(rgb(p.accent)),
                )
            })
            .when(indicator_bottom, |row| {
                row.child(
                    div()
                        .debug_selector(|| "rebase-drop-indicator".into())
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(px(2.))
                        .bg(rgb(p.accent)),
                )
            })
            .child(div().flex_1().min_w_0().truncate().child(text))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.selected = index;
                this.focus.focus(window, cx);
                cx.notify();
            }));
        #[cfg(any(test, feature = "test-support"))]
        let row = {
            use gpui_kit::base::ElementExt as _;
            let drawing = self.drawing.clone();
            row.when(index == 0, |row| {
                row.on_prepaint(move |bounds, _, _| drawing.borrow_mut().first = Some(bounds))
            })
        };
        row.into_any_element()
    }
}

impl Render for RebaseForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !cx.has_active_drag() {
            self.drag_target = None;
        }
        self.body.reveal(window, cx);
        let (issue, changed_base) = self.notices(cx);
        let sequence = self.fit.start(Room {
            viewport: window.viewport_size(),
            text: appearance::ui_text(12.),
            changed_base,
            issue,
            error: self.error.clone(),
        });
        Fitted {
            form: cx.entity().downgrade(),
            fit: self.fit.clone(),
            element: Some(self.content(sequence, window, cx)),
            sequence,
            room: appearance::button_ring_room(cx),
        }
    }
}

impl RebaseForm {
    pub fn notices(&self, cx: &App) -> (Option<String>, bool) {
        let issue = self
            .plan
            .as_ref()
            .and_then(|plan| plan.validate_steps(&self.steps).err())
            .map(|error| error.to_string());
        let changed_base = self
            .plan
            .as_ref()
            .is_some_and(|plan| plan.base_revision != self.base.read(cx).value().trim());
        (issue, changed_base)
    }

    fn content(
        &mut self,
        sequence: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.fit.content.set(None);
        self.fit.list.set(None);
        let p = palette(cx);
        let (issue, changed_base) = self.notices(cx);
        let (refused, dimmed) = self.refusal(cx);
        let refusing = |control: Button, key: &'static str, unavailable: bool| {
            refusing(
                control,
                || key.into(),
                unavailable || refused,
                unavailable || dimmed,
            )
        };
        let list = uniform_list(
            "rebase-sequence",
            self.steps.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                let visible_end = range.end;
                range
                    .map(|index| this.row(index, visible_end, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .size_full()
        .track_scroll(&self.scroll)
        .on_scroll(chain_uniform_list_wheel(
            self.scroll.clone(),
            self.rest.clone(),
        ));
        let rested = {
            let (scroll, rest) = (self.scroll.clone(), self.rest.clone());
            move |_: Vec<Bounds<Pixels>>, _: &mut Window, _: &mut App| {
                rest.set(scroll.0.borrow().base_handle.offset().y);
            }
        };
        let room = appearance::button_ring_room(cx);
        let field = self.base.read(cx).focus_handle(cx);
        let load = self.body.focus("load-rebase-commits", cx);
        let ringed = self.host.focus_ring_shows(&self.focus, cx);
        let observe = self.body.observe();
        #[cfg(any(test, feature = "test-support"))]
        let observe = {
            let (painted, drawing) = (self.painted.clone(), self.drawing.clone());
            let (focus, scroll) = (self.focus.clone(), self.body.scroll().clone());
            move |bounds, window: &mut Window, cx: &mut App| {
                observe(bounds, window, cx);
                let mut frame = std::mem::take(&mut *drawing.borrow_mut());
                frame.viewport = scroll.bounds();
                frame.offset = scroll.offset().y;
                frame.on_sequence = focus.is_focused(window);
                painted.borrow_mut().push(frame);
            }
        };
        let field_row = self
            .body
            .controls(vec![Some(field), Some(load.clone())], room);
        #[cfg(any(test, feature = "test-support"))]
        let field_row = {
            let drawing = self.drawing.clone();
            move |bounds: Vec<Bounds<Pixels>>, window: &mut Window, cx: &mut App| {
                drawing.borrow_mut().load = bounds.get(1).copied();
                field_row(bounds, window, cx)
            }
        };
        let sequence_control = self.body.control(self.focus.clone(), room);
        #[cfg(any(test, feature = "test-support"))]
        let sequence_control = {
            let drawing = self.drawing.clone();
            move |bounds: Vec<Bounds<Pixels>>, window: &mut Window, cx: &mut App| {
                drawing.borrow_mut().list = bounds.iter().copied().reduce(|a, b| a.union(&b));
                sequence_control(bounds, window, cx)
            }
        };
        let body = native_accessibility::clips_children(
            div()
                .on_children_prepainted(observe)
                .id("rebase-plan-scroll")
                .debug_selector(|| "rebase-plan-scroll".into())
                .min_h_0()
                .max_h((window.viewport_size().height - px(240.)).max(px(160.)) + room)
                .px(room)
                .mx(-room)
                .pb(room)
                .overflow_y_scroll()
                .track_scroll(self.body.scroll())
                .on_action(cx.listener(|this, _: &Enter, _, cx| {
                    this.field_return.note(cx);
                    cx.propagate();
                }))
                .on_action(cx.listener(Self::confirm_in_field))
                .on_action(cx.listener(|this, _: &Escape, window, cx| {
                    this.cancel_or_close(window, cx);
                    cx.stop_propagation();
                }))
                .on_action(cx.listener(|this, _: &ClearSearch, window, cx| {
                    this.cancel_or_close(window, cx);
                    cx.stop_propagation();
                }))
                .on_action(cx.listener(|this, _: &Cancel, window, cx| {
                    this.cancel_or_close(window, cx);
                    cx.stop_propagation();
                }))
                .child(marked(
                    &self.fit.content,
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            label(
                                "rebase-base-explanation",
                                "Base stays unchanged. Review up to 100 commits after it on the current branch. Merge-preserving and root rewrites are unsupported.",
                            )
                            .text_size(appearance::ui_text(12.)),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .items_center()
                                .on_children_prepainted(field_row)
                                .child(
                                    div()
                                        .flex_1()
                                        .debug_selector(|| "rebase-base-field".into())
                                        .child(
                                            Input::new(&self.base)
                                                .aria_label("Exclusive base revision"),
                                        ),
                                )
                                .child(
                                    refusing(
                                        button(
                                            "load-rebase-commits",
                                            if self.pending {
                                                "Loading…"
                                            } else {
                                                "Load commits"
                                            },
                                            "",
                                            false,
                                        )
                                        .track_focus(&load)
                                        .debug_selector(|| "load-rebase-commits".into()),
                                        "load-rebase-commits",
                                        self.pending,
                                    )
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.load(window, cx);
                                    })),
                                ),
                        )
                        .when_some(self.plan.as_ref(), |element, plan| {
                            let actions: Vec<_> = (0..ACTIONS.len())
                                .map(|index| self.body.focus(("rebase-action", index), cx))
                                .collect();
                            let move_up = self.body.focus("rebase-move-up", cx);
                            let move_down = self.body.focus("rebase-move-down", cx);
                            let acknowledge = (!plan.known_published_refs.is_empty())
                                .then(|| self.body.focus("acknowledge-rebase-published", cx));
                            let review = self.body.focus("review-interactive-rebase", cx);
                            let row: Vec<_> = actions
                                .iter()
                                .chain([&move_up, &move_down])
                                .cloned()
                                .map(Some)
                                .collect();
                            element
                                .child(
                                    label(
                                        "rebase-resolved-base",
                                        format!(
                                            "{} · {} · base {} · branch tip {}",
                                            plan.branch,
                                            counted(plan.commits.len(), "commit", "commits"),
                                            &plan.base[..10],
                                            &plan.head[..10]
                                        ),
                                    )
                                    .text_size(appearance::ui_text(12.))
                                    .text_color(rgb(p.muted)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap_1()
                                        .on_children_prepainted(self.body.controls(row, room))
                                        .children(ACTIONS.into_iter().zip(&actions).map(
                                            |(action, focus)| {
                                                let active = self
                                                    .steps
                                                    .get(self.selected)
                                                    .is_some_and(|step| step.action == action);
                                                button(
                                                    action.label(),
                                                    action.label(),
                                                    "",
                                                    active,
                                                )
                                                .track_focus(focus)
                                                .debug_selector(move || {
                                                    format!(
                                                        "rebase-action-{}",
                                                        action.label().to_lowercase()
                                                    )
                                                })
                                                .toggled(active)
                                                .disabled(self.pending)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.choose(action, cx);
                                                }))
                                            },
                                        ))
                                        .child(
                                            button("rebase-move-up", "Move up", "", false)
                                                .track_focus(&move_up)
                                                .debug_selector(|| "rebase-move-up".into())
                                                .disabled(self.pending || self.selected == 0)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.move_selected(true, cx);
                                                })),
                                        )
                                        .child(
                                            button("rebase-move-down", "Move down", "", false)
                                                .track_focus(&move_down)
                                                .debug_selector(|| "rebase-move-down".into())
                                                .disabled(
                                                    self.pending
                                                        || self.selected + 1 >= self.steps.len(),
                                                )
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.move_selected(false, cx);
                                                })),
                                        ),
                                )
                                .child(marked(
                                    &self.fit.list,
                                    div()
                                        .flex()
                                        .flex_col()
                                        .on_children_prepainted(sequence_control)
                                        .child(native_accessibility::clips_children(
                                            div()
                                                .on_children_prepainted(rested)
                                                .id("rebase-list-focus")
                                                .debug_selector(|| "rebase-list-focus".into())
                                                .role(Role::ListBox)
                                                .aria_label("Planned commits, oldest first")
                                                .tab_stop(true)
                                                .key_context("RebaseSequence")
                                                .track_focus(&self.focus)
                                                .h(sequence)
                                                .border_1()
                                                .border_color(rgb(if ringed {
                                                    p.accent
                                                } else {
                                                    p.border
                                                }))
                                                .rounded(px(5.))
                                                .overflow_hidden()
                                                .on_drag_move(cx.listener(Self::update_drag_move))
                                                .on_drop(cx.listener(Self::finish_drag_drop))
                                                .on_action(cx.listener(
                                                    |this, _: &MoveCommitUp, _, cx| {
                                                        this.move_selected(true, cx);
                                                    },
                                                ))
                                                .on_action(cx.listener(
                                                    |this, _: &MoveCommitDown, _, cx| {
                                                        this.move_selected(false, cx);
                                                    },
                                                ))
                                                .on_key_down(cx.listener(
                                                    |this, event: &KeyDownEvent, window, cx| {
                                                        let key = event.keystroke.key.as_str();
                                                        if key == "escape" && cx.has_active_drag() {
                                                            this.cancel_or_close(window, cx);
                                                            cx.stop_propagation();
                                                        } else if matches!(
                                                            key,
                                                            "up" | "down" | "home" | "end"
                                                        ) && !this.steps.is_empty()
                                                        {
                                                            this.selected = match key {
                                                                "up" => {
                                                                    this.selected.saturating_sub(1)
                                                                }
                                                                "down" => (this.selected + 1)
                                                                    .min(this.steps.len() - 1),
                                                                "home" => 0,
                                                                _ => this.steps.len() - 1,
                                                            };
                                                            this.scroll.scroll_to_item(
                                                                this.selected,
                                                                ScrollStrategy::Center,
                                                            );
                                                            cx.stop_propagation();
                                                            cx.notify();
                                                        } else if let Some(action) = match key {
                                                            "p" => Some(RebaseAction::Pick),
                                                            "r" => Some(RebaseAction::Reword),
                                                            "e" => Some(RebaseAction::Edit),
                                                            "s" => Some(RebaseAction::Squash),
                                                            "f" => Some(RebaseAction::Fixup),
                                                            "d" => Some(RebaseAction::Drop),
                                                            _ => None,
                                                        } {
                                                            this.choose(action, cx);
                                                            cx.stop_propagation();
                                                        }
                                                    },
                                                ))
                                                .child(list),
                                        )),
                                ))
                                .child(
                                    keyboard_help()
                                        .text_size(appearance::ui_text(11.))
                                        .text_color(rgb(p.muted)),
                                )
                                .when_some(acknowledge, |element, acknowledge| {
                                    element
                                        .child(
                                            label(
                                                "rebase-published-warning",
                                                format!(
                                                    "History rewrite warning: these commits are known to {}. Other people may depend on their IDs.",
                                                    plan.known_published_refs.join(", ")
                                                ),
                                            )
                                            .text_size(appearance::ui_text(12.))
                                            .text_color(rgb(p.warning)),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .on_children_prepainted(
                                                    self.body.control(acknowledge.clone(), room),
                                                )
                                                .child(
                                                    button(
                                                        "acknowledge-rebase-published",
                                                        if self.acknowledged {
                                                            "Acknowledged: rewrite known shared commits"
                                                        } else {
                                                            "I understand these commits may be shared"
                                                        },
                                                        "",
                                                        self.acknowledged,
                                                    )
                                                    .track_focus(&acknowledge)
                                                    .debug_selector(|| {
                                                        "acknowledge-rebase-published".into()
                                                    })
                                                    .toggled(self.acknowledged)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.acknowledged = !this.acknowledged;
                                                        cx.notify();
                                                    })),
                                                ),
                                        )
                                })
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .on_children_prepainted(
                                            self.body.control(review.clone(), room),
                                        )
                                        .child(
                                            refusing(
                                                button(
                                                    "review-interactive-rebase",
                                                    "Review rebase…",
                                                    "",
                                                    true,
                                                )
                                                .track_focus(&review)
                                                .debug_selector(|| {
                                                    "review-interactive-rebase".into()
                                                }),
                                                "review-interactive-rebase",
                                                self.pending
                                                    || issue.is_some()
                                                    || changed_base
                                                    || (!plan.known_published_refs.is_empty()
                                                        && !self.acknowledged),
                                            )
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.review(window, cx);
                                            })),
                                        ),
                                )
                        })
                        .when(changed_base, |element| {
                            element.child(
                                label(
                                    "rebase-base-changed",
                                    "Base edited: load commits again to update the sequence.",
                                )
                                .text_size(appearance::ui_text(12.))
                                .text_color(rgb(p.warning)),
                            )
                        })
                        .children(issue.as_ref().map(|issue| {
                            label("rebase-invalid-plan", issue.clone())
                                .text_size(appearance::ui_text(12.))
                                .text_color(rgb(p.warning))
                        }))
                        .children(
                            self.error
                                .as_ref()
                                .filter(|error| issue.as_deref() != Some(error.as_str()))
                                .map(|error| {
                                    error_line(
                                        "rebase-form-error",
                                        error,
                                        Some(appearance::ui_text(12.)),
                                        window,
                                        cx,
                                    )
                                    .text_color(rgb(p.warning))
                                }),
                        ),
                )),
        );
        div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .child(body)
            .child(
                div()
                    .debug_selector(|| "rebase-plan-scrollbar".into())
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(-Scrollbar::width() - room)
                    .w(Scrollbar::width())
                    .child(
                        Scrollbar::vertical(self.body.scroll())
                            .id("rebase-plan-scrollbar")
                            .mode(ScrollbarMode::Always)
                            .viewport_from_layout(),
                    ),
            )
            .into_any_element()
    }
}

pub fn build_rebase_dialog(
    dialog: AlertDialog,
    host: Rc<dyn InteractiveRebaseHost>,
    path: Option<PathBuf>,
    draft: Entity<RebaseForm>,
    window: &mut Window,
    cx: &App,
) -> AlertDialog {
    let close = draft.clone();
    let cancel = draft.clone();
    let button_close = draft.clone();
    let shown = draft;
    let review_host = Rc::clone(&host);
    let review_path = path.clone();
    dialog
        .title(
            native_accessibility::dialog_title("interactive-rebase-title", "Edit local commits")
                .debug_selector(|| "interactive-rebase-title".into()),
        )
        .width(appearance::dialog_width(px(720.), window))
        .max_h(dialog_max_height(window))
        .gap(DIALOG_FOOTER_GAP - appearance::button_ring_room(cx))
        .content(move |content, _, _| content.min_h_0().child(shown.clone()))
        .footer(
            DialogFooter::new()
                .flex_wrap()
                .child(
                    button("close-rebase-plan", "Close", "", false)
                        .debug_selector(|| "dialog-dismiss: Close".into())
                        .on_click(move |_, window, cx| {
                            button_close.update(cx, |form, cx| form.close(window, cx));
                        }),
                )
                .child(RebaseDialogRefusing {
                    host,
                    path,
                    build: Box::new(move |refused, dimmed| {
                        let host = Rc::clone(&review_host);
                        let path = review_path;
                        refusing(
                            button(
                                "review-previous-rewrite",
                                "Review last rewritten series…",
                                "",
                                false,
                            )
                            .debug_selector(|| "review-previous-rewrite".into()),
                            || "review-previous-rewrite".into(),
                            refused,
                            dimmed,
                        )
                        .on_click(move |_, window, cx| {
                            if host.dialog_refusal(path.as_deref(), cx).0 {
                                return;
                            }
                            window.close_dialog(cx);
                            host.open_rewrite_review(window, cx);
                        })
                        .into_any_element()
                    }),
                }),
        )
        .on_ok(move |_, window, cx| {
            close.update(cx, |form, cx| form.close(window, cx));
            false
        })
        .on_cancel(move |_, window, cx| {
            cancel.update(cx, |form, cx| form.cancel_or_close(window, cx));
            false
        })
}

pub struct MessageForm {
    host: Rc<dyn InteractiveRebaseHost>,
    pub expected: InteractiveRebaseResume,
    pub editor: Option<Entity<TextareaState>>,
    pub error: Option<String>,
    pub closed: bool,
    pub key: recovery_drafts::Key,
    pub recovered: Option<recovery_drafts::Draft>,
    pub accepted: String,
    pub durable_status: String,
    _subscription: Option<Subscription>,
}

impl MessageForm {
    pub fn new(
        host: Rc<dyn InteractiveRebaseHost>,
        expected: InteractiveRebaseResume,
        key: recovery_drafts::Key,
        recovered: Option<recovery_drafts::Draft>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = expected.message.as_ref().map(|message| {
            cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(10)
                    .default_value(message.clone())
            })
        });
        let subscription = editor.as_ref().map(|editor| {
            let persist_host = Rc::clone(&host);
            cx.subscribe_in(editor, window, move |this, editor, event: &InputEvent, window, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                if editor.read(cx).text().len() > 1024 * 1024 || editor.read(cx).value().contains('\0') {
                    editor.update(cx, |editor, cx| editor.set_value(this.accepted.clone(), window, cx));
                    set_error_line(
                        &mut this.error,
                        "Message edits are limited to 1 MiB without NUL bytes. The previous draft is preserved.",
                        window,
                        cx,
                    );
                    cx.notify();
                    return;
                }
                let value = editor.read(cx).value().to_string();
                this.accepted = value.clone();
                let key = this.key.clone();
                persist_host.persist_recovery_draft(key, Some(value), window, cx);
                cx.notify();
            })
        });
        Self {
            host,
            accepted: expected.message.clone().unwrap_or_default(),
            durable_status: "Edits save automatically outside the repository".into(),
            expected,
            key,
            recovered,
            _subscription: subscription,
            editor,
            error: None,
            closed: false,
        }
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.host
            .close_rebase_dialog(Some(&self.expected.root), window, cx);
    }

    fn refusal(&self, cx: &App) -> (bool, bool) {
        self.host
            .dialog_refusal(Some(self.expected.root.as_path()), cx)
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed || self.refusal(cx).0 {
            return;
        }
        let message = self
            .editor
            .as_ref()
            .map(|editor| editor.read(cx).value().to_string());
        if message.as_ref().is_some_and(|message| {
            message.trim().is_empty() || message.len() > 1024 * 1024 || message.contains('\0')
        }) {
            set_error_line(
                &mut self.error,
                "Enter a nonempty message of at most 1 MiB without NUL bytes.",
                window,
                cx,
            );
            cx.notify();
            return;
        }
        let expected = self.expected.clone();
        let path = expected.root.clone();
        let staged = expected
            .operation
            .staged_paths
            .iter()
            .map(|path| path.to_string_lossy())
            .collect::<Vec<_>>()
            .join("\n");
        let explanation = format!(
            "Continue rebasing {} with {}.\n\n{}\n\n{}\n\nGit applies its normal message cleanup, hooks and signing. Later message edits and conflicts pause again. Closing this review keeps the operation paused.",
            expected.operation.branch,
            counted(
                expected.operation.staged_paths.len(),
                "staged path",
                "staged paths"
            ),
            staged,
            message
                .as_deref()
                .unwrap_or("No current message edit is required; continue the pending sequence.")
        );
        let command =
            WriteCommand::InteractiveRebase(Arc::new(InteractiveRebaseCommand::Continue {
                expected,
                message,
            }));
        if self
            .host
            .confirm_rebase_continue(&path, explanation, command, window, cx)
        {
            self.closed = true;
        }
    }
}

impl Render for MessageForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let durable_status = self.durable_status.clone();
        native_accessibility::clips_children(
            div()
                .id("rebase-message-scroll")
                .max_h((window.viewport_size().height - px(240.)).max(px(160.)))
                .overflow_y_scroll()
                .on_action(cx.listener(|this, _: &Escape, window, cx| {
                    this.close(window, cx);
                    cx.stop_propagation();
                }))
                .on_action(cx.listener(|this, _: &ClearSearch, window, cx| {
                    this.close(window, cx);
                    cx.stop_propagation();
                }))
                .on_action(cx.listener(|this, _: &Cancel, window, cx| {
                    this.close(window, cx);
                    cx.stop_propagation();
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            label(
                                "rebase-resume-state",
                                format!(
                                    "{} · Base: {} · {}",
                                    self.expected.operation.branch,
                                    self.expected.operation.target_label,
                                    counted(
                                        self.expected.operation.staged_paths.len(),
                                        "staged path",
                                        "staged paths"
                                    )
                                ),
                            )
                            .text_size(appearance::ui_text(12.)),
                        )
                        .when_some(
                            self.expected.operation.commit.as_ref(),
                            |element, commit| {
                                element.child(
                                    label(
                                        "rebase-resume-commit",
                                        format!("Replaying original commit {commit}"),
                                    )
                                    .text_size(appearance::ui_text(12.)),
                                )
                            },
                        )
                        .child(
                            label(
                                "rebase-message-explanation",
                                "Review Git's pending commit message. Git uses its configured cleanup rules for comments and whitespace, hooks, author identity, and signing. Your edited draft is retained when this dialog closes.",
                            )
                            .text_size(appearance::ui_text(12.))
                            .text_color(rgb(p.muted)),
                        )
                        .when_some(self.recovered.clone(), |element, recovered| {
                            let valid = recovered.key == self.key;
                            let copy = recovered.text.clone();
                            let mark =
                                copy_feedback::Mark::new("copy-rebase-draft", &recovered.key);
                            let copy_mark = mark.clone();
                            element.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        label(
                                            "rebase-recovered-context",
                                            if valid {
                                                "A saved message matches this rebase, staged index and Git message. Restore it to review before Continue."
                                            } else {
                                                "Saved message source changed. Copy the saved text to recover it; it cannot replace this message automatically."
                                            },
                                        )
                                        .text_color(rgb(if valid { p.muted } else { p.warning })),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .gap_2()
                                            .child(
                                                copy_feedback::copy_button(
                                                    mark,
                                                    "Copy saved text",
                                                    "",
                                                    cx,
                                                )
                                                .on_click(
                                                    move |_, window, cx| {
                                                        copy_feedback::copy(
                                                            window,
                                                            cx,
                                                            Some(copy_mark.clone()),
                                                            "saved message",
                                                            copy.clone(),
                                                        );
                                                    },
                                                ),
                                            )
                                            .child(
                                                button(
                                                    "restore-rebase-draft",
                                                    "Restore saved message",
                                                    "",
                                                    false,
                                                )
                                                .disabled(!valid || self.editor.is_none())
                                                .on_click(
                                                    cx.listener(move |this, _, window, cx| {
                                                        if valid {
                                                            if let Some(editor) = &this.editor {
                                                                editor.update(cx, |editor, cx| {
                                                                    editor.set_value(
                                                                        recovered.text.clone(),
                                                                        window,
                                                                        cx,
                                                                    );
                                                                });
                                                            }
                                                            this.recovered = None;
                                                            cx.notify();
                                                        }
                                                    }),
                                                ),
                                            ),
                                    ),
                            )
                        })
                        .when_some(self.editor.as_ref(), |element, editor| {
                            element.child(tab_leaves(
                                Textarea::new(editor)
                                    .h(px(240.))
                                    .aria_label("Rebase commit message"),
                            ))
                        })
                        .child(
                            label("rebase-draft-save-status", durable_status)
                                .text_size(appearance::ui_text(11.))
                                .text_color(rgb(p.muted)),
                        )
                        .when(self.editor.is_none(), |element| {
                            element.child(
                                label(
                                    "rebase-no-message",
                                    "No message is pending. Continue will replay the next planned step and pause if a message or conflict needs attention.",
                                )
                                .text_size(appearance::ui_text(12.)),
                            )
                        })
                        .children(self.error.as_ref().map(|error| {
                            error_line(
                                "rebase-message-error",
                                error,
                                Some(appearance::ui_text(12.)),
                                window,
                                cx,
                            )
                            .text_color(rgb(p.warning))
                        }))
                        .child(
                            {
                                let (refused, dimmed) = self.refusal(cx);
                                refusing(
                                    button(
                                        "review-rebase-continue",
                                        "Review Continue…",
                                        "",
                                        true,
                                    )
                                    .debug_selector(|| "review-rebase-continue".into()),
                                    || "review-rebase-continue".into(),
                                    refused,
                                    dimmed,
                                )
                            }
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                        ),
                ),
        )
    }
}

pub fn build_message_dialog(
    dialog: AlertDialog,
    form: Entity<MessageForm>,
    window: &mut Window,
) -> AlertDialog {
    let close = form.clone();
    let cancel = form.clone();
    let button_close = form.clone();
    dialog
        .title(native_accessibility::dialog_title(
            "rebase-message-title",
            "Continue rebase",
        ))
        .width(appearance::dialog_width(px(640.), window))
        .max_h(dialog_max_height(window))
        .child(form)
        .footer(DialogFooter::new().child(
            button("close-rebase-message", "Close", "", false).on_click(move |_, window, cx| {
                button_close.update(cx, |form, cx| form.close(window, cx));
            }),
        ))
        .on_ok(move |_, window, cx| {
            close.update(cx, |form, cx| form.close(window, cx));
            false
        })
        .on_cancel(move |_, window, cx| {
            cancel.update(cx, |form, cx| form.close(window, cx));
            false
        })
}
