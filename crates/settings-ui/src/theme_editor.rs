//! Custom theme editor: the form behind Settings → Your themes.
//!
//! `State` belongs to the window's host (such as `GitTurtle`), like
//! `profiles::State`. While the editor is open, `State::preview` holds the
//! draft palette and the host's `apply_appearance` applies it instead of the
//! saved selection, so the draft uses the one application path
//! (`Palette::apply`) and every later re-application (system appearance, text
//! size) keeps showing it. The first edit of a frame applies in its handler, so
//! the keystroke's own render already shows the draft; later edits in the same
//! frame coalesce to one application at the next frame callback. Return is
//! routed by focus: Name submits, a hex field commits its value and every
//! other control activates itself, so the dialog's own Confirm never saves from
//! Cancel. Cancel, Escape and a closed dialog drop the draft and re-apply the
//! saved selection. Nothing reaches the store until Save, which goes through
//! `Preferences::save_custom_themes` on the serialized preference executor.
//! Export and import use the save and open dialogs and do every file operation
//! on that same executor: an export writes the specification's document through
//! temp-and-rename, an import reads it with the bounded store reader and parses
//! it there, and only the name, the bound and the save are decided on the UI
//! thread. An imported theme is added and highlighted, never applied.

use crate::settings_widgets::{
    self, ROW_RADIUS, planned_rows_top, reveal_in_page, row_hovered, rows_off_boundary,
    setting_description, swatch_run, wrapping_row,
};
use gitturtle_prefs::{self as preferences, MAX_CUSTOM_THEMES};
use gitturtle_theme::text_cut;
use gitturtle_ui::{
    LABEL_INSET, a11y as native_accessibility,
    appearance::{
        self, Palette, ThemeChoice,
        custom::{
            self, CustomTheme, ImportedTheme, ReadabilityIssue, ResolvedTheme, ThemeSelection,
            TokenGroup, TokenKind,
        },
        palette,
    },
    controls::{button, icon},
    focus_reveal::{FocusReveal, Trigger},
    focus_ring, mono,
    text_layout::{detail_start, styled_message},
    trace_enabled,
};
use gpui_kit::{
    base::{FocusableExt, Scrollbar, ScrollbarMode},
    component::{
        Disableable, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
        dialog::{Confirm, DialogKind},
        input::{Input, InputEvent, InputState},
        menu::{PopupMenu, PopupMenuItem},
        tooltip::Tooltip,
    },
    prelude::FluentBuilder,
    *,
};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    time::Instant,
};

pub use gitturtle_ui::text_layout::{STATUS_BAR_HEIGHT, status_bar_top};

/// Space kept between the dialog's body/footer and its bottom panel edge.
pub const DIALOG_FOOTER_GAP: Pixels = px(16.);

pub type BaseMenuBuilder = Rc<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

/// Host capabilities required by [`YourThemesCard`], [`ThemeForm`], and the
/// custom-theme editor/import/export workflows. Implemented by `WeakEntity<GitTurtle>`
/// in `crates/app` and by `TestThemeEditorHost` in standalone `crates/settings-ui` tests.
pub trait ThemeEditorHost: 'static {
    fn custom_themes(&self, cx: &App) -> Vec<CustomTheme>;
    fn set_custom_themes(&self, themes: Vec<CustomTheme>, cx: &mut App);
    fn settings_theme(&self, cx: &App) -> (ThemeSelection, bool);
    fn set_settings_theme(
        &self,
        theme: ThemeSelection,
        follow_system: bool,
        window: &mut Window,
        cx: &mut App,
    );
    fn effective_theme(&self, cx: &App) -> ResolvedTheme;
    fn focus_ring(&self, cx: &App) -> focus_ring::FocusRing;
    fn page_focus(&self, id: &'static str, cx: &mut App) -> FocusHandle;
    fn app_focus(&self, cx: &App) -> FocusHandle;
    fn on_settings_page(&self, cx: &App) -> bool;
    fn apply_appearance(&self, window: &mut Window, cx: &mut App);
    fn notify_settings_page(&self, cx: &mut App);
    fn save_preferences(&self, window: &mut Window, cx: &mut App);
    fn keep_in_view_bounds(
        &self,
        handles: Vec<Option<FocusHandle>>,
        bounds: Vec<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut App,
    );
    fn with_state(&self, cx: &App, f: &mut dyn FnMut(&State, &App));
    fn with_state_mut(&self, cx: &mut App, f: &mut dyn FnMut(&mut State, &mut App));
    fn run_save_custom_themes(
        &self,
        themes: Vec<CustomTheme>,
        cx: &mut App,
    ) -> Task<Result<anyhow::Result<Vec<CustomTheme>>, ()>>;
    fn prompt_new_theme_path(
        &self,
        suggested_name: String,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<PathBuf>, String>>;
    fn run_export_job(
        &self,
        document: PathBuf,
        bytes: Vec<u8>,
        cx: &mut App,
    ) -> Task<Result<anyhow::Result<()>, ()>>;
    fn prompt_import_theme_path(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<PathBuf>, String>>;
    fn run_import_job(
        &self,
        path: PathBuf,
        cx: &mut App,
    ) -> Task<Result<anyhow::Result<Result<ImportedTheme, String>>, ()>>;

    #[cfg(any(test, feature = "test-support"))]
    fn record_theme_header_actions(
        &self,
        _names: &[(String, String)],
        _tooltips: &[(String, String); 2],
        _cx: &App,
    ) {
    }

    #[cfg(any(test, feature = "test-support"))]
    fn extend_theme_row_action_names(&self, _names: &[(String, String)], _cx: &App) {}

    fn build_base_menu(&self, button: Button, build: BaseMenuBuilder) -> AnyElement {
        use gpui_kit::component::menu::DropdownMenu as _;
        button
            .dropdown_menu(move |menu, window, cx| build(menu, window, cx))
            .into_any_element()
    }
}

/// Synchronous host access used when the caller already holds `&mut Host` (such
/// as `GitTurtle` methods) and cannot re-entrantly borrow `Entity<Host>`.
pub trait ThemeEditorSync {
    fn app_cx(&mut self) -> &mut App;
    fn custom_themes(&self) -> Vec<CustomTheme>;
    fn settings_theme(&self) -> (ThemeSelection, bool);
    fn effective_theme(&self) -> ResolvedTheme;
    fn focus_ring(&self) -> focus_ring::FocusRing;
    fn page_focus(&mut self, id: &'static str) -> FocusHandle;
    fn on_settings_page(&self) -> bool;
    fn apply_appearance(&mut self, window: &mut Window);
    fn notify_settings_page(&mut self);
    fn with_state(&self, f: &mut dyn FnMut(&State, &App));
    fn with_state_mut(&mut self, f: &mut dyn FnMut(&mut State, &mut App));
    fn run_save_custom_themes(
        &mut self,
        themes: Vec<CustomTheme>,
    ) -> Task<Result<anyhow::Result<Vec<CustomTheme>>, ()>>;
    fn prompt_new_theme_path(
        &mut self,
        suggested_name: String,
        window: &mut Window,
    ) -> Task<Result<Option<PathBuf>, String>>;
    fn prompt_import_theme_path(
        &mut self,
        window: &mut Window,
    ) -> Task<Result<Option<PathBuf>, String>>;
}

struct HostSync<'a>(&'a Rc<dyn ThemeEditorHost>, &'a mut App);

impl ThemeEditorSync for HostSync<'_> {
    fn app_cx(&mut self) -> &mut App {
        self.1
    }

    fn custom_themes(&self) -> Vec<CustomTheme> {
        self.0.custom_themes(self.1)
    }

    fn settings_theme(&self) -> (ThemeSelection, bool) {
        self.0.settings_theme(self.1)
    }

    fn effective_theme(&self) -> ResolvedTheme {
        self.0.effective_theme(self.1)
    }

    fn focus_ring(&self) -> focus_ring::FocusRing {
        self.0.focus_ring(self.1)
    }

    fn page_focus(&mut self, id: &'static str) -> FocusHandle {
        self.0.page_focus(id, self.1)
    }

    fn on_settings_page(&self) -> bool {
        self.0.on_settings_page(self.1)
    }

    fn apply_appearance(&mut self, window: &mut Window) {
        self.0.apply_appearance(window, self.1);
    }

    fn notify_settings_page(&mut self) {
        self.0.notify_settings_page(self.1);
    }

    fn with_state(&self, f: &mut dyn FnMut(&State, &App)) {
        self.0.with_state(self.1, f);
    }

    fn with_state_mut(&mut self, f: &mut dyn FnMut(&mut State, &mut App)) {
        self.0.with_state_mut(self.1, f);
    }

    fn run_save_custom_themes(
        &mut self,
        themes: Vec<CustomTheme>,
    ) -> Task<Result<anyhow::Result<Vec<CustomTheme>>, ()>> {
        self.0.run_save_custom_themes(themes, self.1)
    }

    fn prompt_new_theme_path(
        &mut self,
        suggested_name: String,
        window: &mut Window,
    ) -> Task<Result<Option<PathBuf>, String>> {
        self.0.prompt_new_theme_path(suggested_name, window, self.1)
    }

    fn prompt_import_theme_path(
        &mut self,
        window: &mut Window,
    ) -> Task<Result<Option<PathBuf>, String>> {
        self.0.prompt_import_theme_path(window, self.1)
    }
}

/// The Settings page's scroll, which reveals a control only when the
/// keyboard moves focus onto it: a click on a partly visible control scrolls
/// nothing.
type RowFocusList = Rc<std::cell::RefCell<Vec<(u32, FocusHandle, [FocusHandle; 3])>>>;

#[derive(Clone)]
struct SettingsPage(FocusReveal);

impl Default for SettingsPage {
    fn default() -> Self {
        Self(FocusReveal::new(Trigger::Keyboard))
    }
}

#[derive(Clone, Default)]
pub struct State {
    pub form: Option<Entity<ThemeForm>>,
    /// The draft the open editor shows; `apply_appearance` applies it in place
    /// of the saved selection.
    pub preview: Option<Palette>,
    /// The next frame callback is registered; drafts until then coalesce.
    pub preview_scheduled: bool,
    /// A later draft of the same frame is waiting for that callback.
    pub preview_dirty: bool,
    /// The Your themes card tracks this handle (not a tab stop), so focus can
    /// return to New theme… after a delete removes the focused row.
    card_focus: Rc<std::cell::OnceCell<FocusHandle>>,
    /// A delete finished: New theme… takes focus once a frame has drawn the
    /// card without the row (`return_focus_after_delete`).
    pub focus_after_delete: Option<DeleteFocus>,
    /// What the open editor was opened from: New theme… (`Some(None)`) or
    /// the edited theme's Edit… (`Some(Some(id))`). The editor's close gives
    /// focus back to that control and brings it into view
    /// (`reveal_theme_editor_opener`), except a new theme's Save,
    /// which gives it to the saved theme's Edit….
    pub opened_from: Option<Option<u32>>,
    /// Custom-theme saves submitted from this window and not yet answered.
    /// Only their replies replace `custom_themes`.
    pub pending_saves: usize,
    /// A failed delete, export or import, shown in the Your themes card.
    pub error: Option<String>,
    /// A finished export or import, shown in the Your themes card.
    pub notice: Option<String>,
    /// A native theme dialog or a theme file job is in flight. The card's
    /// actions wait for it, so one transfer has one visible owner.
    pub transfer_pending: bool,
    /// The theme the last import added. The card highlights that row; the
    /// window's own theme is untouched.
    pub imported: Option<u32>,
    /// The Your themes card's warning counts, by theme id and palette, so a
    /// Settings frame does not rerun the readability rules for every theme.
    warning_counts: Rc<std::cell::RefCell<Vec<(u32, Palette, usize)>>>,
    /// The Your themes rows' viewport (`settings.rs`): `min(rows, 8)` rows
    /// tall and virtualized with `uniform_list`, so a Settings frame lays out
    /// at most eight rows however many themes are saved.
    rows_scroll: UniformListScrollHandle,
    /// Per saved theme, one focus handle tracked on its Your themes row and
    /// never a tab stop itself, and one tab stop per row action (0 Edit…,
    /// 1 Export…, 2 Delete…) that the action's kit button tracks. The rows are
    /// virtualized, so a row's actions exist only while the row is drawn;
    /// owning their handles keeps an action focused while a scroll takes its
    /// row out of the list, and the row comes back with that focus. The
    /// handles let a render find the row holding focus and scroll it into
    /// view (`focused_row`), and the row's handle lets Tab reach a row's
    /// actions once the row is drawn (`focus_row_action`).
    row_focus: RowFocusList,
    /// What to do with a row once it is drawn: Tab across the viewport
    /// boundary scrolls the row in and the list's next render focuses one of
    /// its actions, or takes the key's step from the action holding focus
    /// (`tab_theme_rows`, `take_row_focus_request`).
    row_focus_request: Rc<std::cell::Cell<Option<(usize, RowFocus)>>>,
    /// The row last scrolled into view because one of its actions held focus,
    /// with that action, so a wheel scroll away from a focused row is not
    /// undone by the next render while Tab onto another of its actions
    /// reveals the row again.
    pub revealed_row: Rc<std::cell::RefCell<Option<(usize, WeakFocusHandle)>>>,
    /// The Settings page's own scroll (`settings.rs`), so that revealing the
    /// row holding focus also brings it, with its focus ring's room, into the
    /// page's viewport and not only into the list's, and every other control
    /// the keyboard focuses is revealed there too. The page starts at its
    /// top whenever Settings is entered (`settings_entered`), as it did while
    /// the offset lived in the page's element state.
    page: SettingsPage,
    /// The window y of the first Your themes row with the page and the list
    /// both at offset zero, recorded each time the page is prepainted: the
    /// page reveal places a row from it before the frame lays the page out.
    rows_anchor: std::rc::Rc<std::cell::Cell<Option<Pixels>>>,
    /// The first live-preview edit, or the open, since the last traced frame,
    /// stamped at its handler's entry. The root render takes it into the
    /// probe that ends `gitturtle.theme_edit_frame_ms`
    /// (`GitTurtle::edit_trace_probe`); later edits before that frame join
    /// the same burst.
    pub edit_started: Option<Instant>,
    /// Test-only: every probe paint, with the draw it belonged to.
    #[cfg(any(test, feature = "test-support"))]
    pub edit_traces: Vec<EditTrace>,
    #[cfg(any(test, feature = "test-support"))]
    pub preview_applications: usize,
    #[cfg(any(test, feature = "test-support"))]
    pub action_names: Rc<std::cell::RefCell<Vec<(String, String)>>>,
    #[cfg(any(test, feature = "test-support"))]
    pub action_tooltips: Rc<std::cell::RefCell<[(String, String); 2]>>,
}

impl State {
    pub fn preview(&self) -> Option<Palette> {
        self.preview
    }

    pub fn save_pending(&self) -> bool {
        self.pending_saves > 0
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Test-only: a failure at the foot of the Your themes card, for a message
    /// no test platform dialog can produce.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_error(&mut self, error: String) {
        self.error = Some(error);
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// An export or import is waiting for its dialog, the file or the store.
    pub fn transfer_pending(&self) -> bool {
        self.transfer_pending
    }

    /// The row the last import added, highlighted until the next card action.
    pub fn imported(&self) -> Option<u32> {
        self.imported
    }

    /// `readability_issues().len()` for each theme, in order; a theme is
    /// recomputed only when its palette changes.
    pub fn warning_counts(&self, themes: &[CustomTheme]) -> Vec<usize> {
        let mut cache = self.warning_counts.borrow_mut();
        let current = themes
            .iter()
            .zip(cache.iter())
            .take_while(|(theme, (id, palette, _))| theme.id == *id && theme.palette == *palette)
            .count();
        if current != themes.len() || current != cache.len() {
            let previous = std::mem::take(&mut *cache);
            *cache = themes
                .iter()
                .map(|theme| {
                    let count = previous
                        .iter()
                        .find(|(id, palette, _)| *id == theme.id && *palette == theme.palette)
                        .map_or_else(|| theme.palette.readability_issues().len(), |c| c.2);
                    (theme.id, theme.palette, count)
                })
                .collect();
        }
        cache.iter().map(|(_, _, count)| *count).collect()
    }

    /// The Your themes card's handle; `focus_next` from it reaches New theme….
    pub fn card_focus(&self, cx: &App) -> FocusHandle {
        self.card_focus.get_or_init(|| cx.focus_handle()).clone()
    }

    /// Take the pending edit stamp for the frame being drawn.
    pub fn take_edit_trace(&mut self) -> Option<Instant> {
        self.edit_started.take()
    }

    /// The Your themes rows' scroll handle.
    pub fn rows_scroll(&self) -> &UniformListScrollHandle {
        &self.rows_scroll
    }

    /// Theme `id`'s row handle and action handles, created on first use and
    /// kept while the theme is saved.
    fn row_handles(&self, id: u32, cx: &App) -> (FocusHandle, [FocusHandle; 3]) {
        let mut rows = self.row_focus.borrow_mut();
        if let Some((_, row, actions)) = rows.iter().find(|(row, ..)| *row == id) {
            return (row.clone(), actions.clone());
        }
        let row = cx.focus_handle();
        let actions = std::array::from_fn(|_| cx.focus_handle().tab_stop(true));
        rows.push((id, row.clone(), actions.clone()));
        (row, actions)
    }

    /// Theme `id`'s row handle.
    pub fn row_focus(&self, id: u32, cx: &App) -> FocusHandle {
        self.row_handles(id, cx).0
    }

    /// The handle of theme `id`'s Edit… (0), Export… (1) or Delete… (2).
    pub fn action_focus(&self, id: u32, action: usize, cx: &App) -> FocusHandle {
        self.row_handles(id, cx).1[action].clone()
    }

    /// Drop the handles of themes no longer saved.
    pub fn retain_row_focus(&self, themes: &[CustomTheme]) {
        self.row_focus
            .borrow_mut()
            .retain(|(id, ..)| themes.iter().any(|theme| theme.id == *id));
    }

    /// The row holding focus, itself or through one of its actions, with the
    /// focused handle, whether or not the row is drawn.
    pub fn focused_row(
        &self,
        themes: &[CustomTheme],
        window: &Window,
        cx: &App,
    ) -> Option<(usize, FocusHandle)> {
        let focused = window.focused(cx)?;
        let rows = self.row_focus.borrow();
        let row = themes.iter().position(|theme| {
            rows.iter().any(|(id, row, actions)| {
                *id == theme.id && (actions.contains(&focused) || row.contains_focused(window, cx))
            })
        })?;
        Some((row, focused))
    }

    /// Whether `focused` (from `focused_row`) is an action whose row is not
    /// drawn: a wheel or scrollbar scroll took the row out of the list while
    /// the action kept focus. The action has no node of its own then, so the
    /// list tracks its handle (`settings.rs`) to keep Tab in the Settings key
    /// context.
    pub fn focus_scrolled_out(
        &self,
        themes: &[CustomTheme],
        focused: &(usize, FocusHandle),
        window: &Window,
        cx: &App,
    ) -> bool {
        !self
            .row_focus(themes[focused.0].id, cx)
            .contains_focused(window, cx)
    }

    /// Ask the list's next render to act on `row` once drawn.
    pub fn request_row_focus(&self, row: usize, focus: RowFocus) {
        self.row_focus_request.set(Some((row, focus)));
    }

    /// The request whose row this render draws, if any; a request for a row
    /// no longer saved is dropped.
    pub fn take_row_focus_request(
        &self,
        drawn: &std::ops::Range<usize>,
        count: usize,
    ) -> Option<(usize, RowFocus)> {
        let (row, focus) = self.row_focus_request.get()?;
        if row >= count {
            self.row_focus_request.set(None);
            return None;
        }
        drawn.contains(&row).then(|| {
            self.row_focus_request.set(None);
            (row, focus)
        })
    }

    /// Act on the row drawn with `handle`. The row's handle is in the tab
    /// order ahead of its actions and is not a stop itself, so the first stop
    /// after it is Edit…, then Export…, then Delete…. A step is the Tab or
    /// Shift-Tab again, dispatched from the row to `tab_theme_rows`
    /// now that the action holding focus is a stop.
    pub fn focus_row_action(
        handle: &FocusHandle,
        focus: RowFocus,
        window: &mut Window,
        cx: &mut App,
    ) {
        match focus {
            RowFocus::Action(action) => {
                handle.focus(window, cx);
                for _ in 0..=action {
                    window.focus_next(cx);
                }
            }
            RowFocus::Step(true) => handle.dispatch_action(&NextThemeAction, window, cx),
            RowFocus::Step(false) => handle.dispatch_action(&PreviousThemeAction, window, cx),
        }
    }

    /// Test-only: the row and action (0 Edit…, 1 Export…, 2 Delete…) holding
    /// focus, whether or not the row is drawn.
    #[cfg(any(test, feature = "test-support"))]
    pub fn focused_row_action(
        &self,
        themes: &[CustomTheme],
        window: &Window,
        cx: &App,
    ) -> Option<(usize, usize)> {
        let focused = window.focused(cx)?;
        let rows = self.row_focus.borrow();
        themes.iter().enumerate().find_map(|(index, theme)| {
            let (.., actions) = rows.iter().find(|(id, ..)| *id == theme.id)?;
            Some((index, actions.iter().position(|action| *action == focused)?))
        })
    }

    /// Scroll the row holding focus into view once per focus change
    /// (`ScrollStrategy::Nearest`), a move to another action of the same row
    /// included; a wheel or scrollbar scroll away from it afterwards is left
    /// alone. Returns the row scrolled to, which the caller also reveals in
    /// the Settings page (`reveal_in_page`).
    pub fn reveal_focused_row(&self, focused: Option<(usize, FocusHandle)>) -> Option<usize> {
        let focused = focused.map(|(row, handle)| (row, handle.downgrade()));
        if *self.revealed_row.borrow() == focused {
            return None;
        }
        let row = focused.as_ref().map(|(row, _)| *row);
        *self.revealed_row.borrow_mut() = focused;
        if let Some(row) = row {
            self.rows_scroll
                .scroll_to_item(row, ScrollStrategy::Nearest);
        }
        row
    }

    /// The Settings page's scroll handle.
    pub fn page_scroll(&self) -> &ScrollHandle {
        self.page.0.scroll()
    }

    /// Reveals a Settings control in the page when the keyboard focuses it.
    pub fn page(&self) -> &FocusReveal {
        &self.page.0
    }

    /// Where the first Your themes row stands with the page and the list at
    /// offset zero, as the page last prepainted it.
    pub fn rows_anchor(&self) -> &std::rc::Rc<std::cell::Cell<Option<Pixels>>> {
        &self.rows_anchor
    }

    /// Settings was entered from another page: the page starts at its top and
    /// the rows' anchor waits for the page's first prepaint.
    pub fn settings_entered(&self) {
        self.page_scroll().set_offset(Point::default());
        self.rows_anchor.set(None);
    }
}

/// What the Your themes list does with a requested row once it draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowFocus {
    /// Focus Edit… (0), Export… (1) or Delete… (2).
    Action(usize),
    /// Tab (`true`) or Shift-Tab from the action holding focus, which had no
    /// tab stop when the key arrived because its row was not drawn.
    Step(bool),
}

/// Test-only: one paint of the edit-frame trace probe.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug)]
pub struct EditTrace {
    /// The handler's entry.
    pub started: Instant,
    /// The probe's paint: the end of `gitturtle.theme_edit_frame_ms`.
    pub ended: Instant,
    /// The root draw that painted it (`GitTurtle::draws.len()` at the time).
    pub draw: usize,
}

gpui_kit::actions!(
    theme_editor,
    [
        NextThemeAction,
        PreviousThemeAction,
        PageUpAction,
        PageDownAction,
        PageTopAction,
        PageBottomAction,
        NextPickerStop,
        PreviousPickerStop
    ]
);

/// The Settings page's key context, deeper than the toolkit root's, so the
/// bindings of [`init`] are tried first and fall through when they do not
/// apply.
pub const SETTINGS_CONTEXT: &str = "GitTurtleSettings";

/// The key context around a row's colour picker, its trigger and its
/// popover ([`step_in_picker`]).
pub const PICKER_CONTEXT: &str = "GitTurtleColorPicker";

/// Tab and Shift-Tab inside Settings walk the Your themes rows through
/// [`tab_theme_rows`] before the toolkit's own tab order, which knows only the
/// rows drawn.
///
/// Page Up, Page Down, Home and End scroll the Settings page. They are bound
/// at the app's root, which holds focus when Settings opens. A focused text
/// field binds them in its own, deeper context, so they keep moving its caret,
/// and on other pages the root passes them on to the focused view's own key
/// handling.
pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", NextThemeAction, Some(SETTINGS_CONTEXT)),
        KeyBinding::new("shift-tab", PreviousThemeAction, Some(SETTINGS_CONTEXT)),
        KeyBinding::new("pageup", PageUpAction, Some("GitTurtle")),
        KeyBinding::new("pagedown", PageDownAction, Some("GitTurtle")),
        KeyBinding::new("home", PageTopAction, Some("GitTurtle")),
        KeyBinding::new("end", PageBottomAction, Some("GitTurtle")),
        // In the kit popover's context inside a row's picker, deeper than the
        // dialog's Tab and below a text field's, which passes Tab on.
        KeyBinding::new(
            "tab",
            NextPickerStop,
            Some("GitTurtleColorPicker > Popover"),
        ),
        KeyBinding::new(
            "shift-tab",
            PreviousPickerStop,
            Some("GitTurtleColorPicker > Popover"),
        ),
    ]);
}

/// Tab (`forward`) or Shift-Tab in a row's open colour picker, whose
/// `trigger` holds its popover: focus moves to the popover's next or
/// previous stop, its swatches (one stop, which the arrow keys move inside)
/// or its hex field, and wraps at either end, so it never rests behind the
/// drawn popover (`DESIGN.md`'s focus rules), which closes only on Escape, a
/// choice or a click outside. The popover is drawn after the dialog, and GPUI's
/// order reaches the dialog's stops past either end of the popover's, so each
/// key steps on round that order until it is back inside the popover. With no
/// other stop in the popover, focus stays where it was.
fn step_in_picker(trigger: &FocusHandle, forward: bool, window: &mut Window, cx: &mut App) {
    let Some(start) = window.focused(cx) else {
        return;
    };
    let mut passed = Vec::new();
    loop {
        if forward {
            window.focus_next(cx);
        } else {
            window.focus_prev(cx);
        }
        let Some(reached) = window.focused(cx) else {
            break;
        };
        if reached == start || passed.contains(&reached) {
            break;
        }
        if trigger.contains_focused(window, cx) && !trigger.is_focused(window) {
            return;
        }
        passed.push(reached);
    }
    window.focus(&start, cx);
}

/// `Instant::now()` when the edit-frame trace runs: under `GITTURTLE_TRACE`,
/// and in tests, where the probe records instead of printing.
fn trace_stamp() -> Option<Instant> {
    (cfg!(any(test, feature = "test-support")) || trace_enabled()).then(Instant::now)
}

/// What a finished custom-theme save means for the window.
enum SaveOutcome {
    Edited {
        id: u32,
        form: WeakEntity<ThemeForm>,
    },
    /// A theme read from a document, which is added and highlighted but never
    /// applied: importing a theme does not change the window's appearance.
    Imported { id: u32, notice: String },
    Deleted {
        id: u32,
        base: ThemeChoice,
        /// What had focus when Delete… was activated: the row's own action in
        /// the keyboard flow. The alert restores it on close, and it goes with
        /// the row.
        previous: Option<FocusHandle>,
    },
}

/// Where a finished delete left keyboard focus.
#[derive(Clone)]
pub struct DeleteFocus {
    /// What had focus when Delete… was activated, which the alert restored:
    /// the deleted row's own action in the keyboard flow.
    pub restored: Option<FocusHandle>,
}

/// The Readability list with no warnings. It names every rule rather than
/// contrast alone: the pressed step is measured in one channel, not as a ratio.
pub const NO_READABILITY_WARNINGS: &str = "Every readability rule is met.";

/// The client-decoration frame between the window's edges and its content,
/// for the lengths that place a modal panel vertically: the toolkit's
/// `window_paddings`, inside which the alert lays itself out, and the frame's
/// 1 px border inside the bottom padding, which the content (and the status
/// bar at its foot) ends above. Server decorations and a tiled edge have
/// neither.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowFrame {
    pub padding_top: Pixels,
    pub padding_bottom: Pixels,
    pub border_bottom: Pixels,
}

impl WindowFrame {
    /// The frame's 1 px border on each untiled side of a client-decorated
    /// window (`window_border` in the toolkit, which `Root` draws).
    pub const BORDER: Pixels = px(1.);

    pub fn of(window: &Window) -> Self {
        Self::new(
            gpui_kit::component::window_paddings(window),
            window.window_decorations(),
        )
    }

    pub fn new(paddings: Edges<Pixels>, decorations: Decorations) -> Self {
        let border_bottom = match decorations {
            Decorations::Client { tiling } if !tiling.bottom => Self::BORDER,
            _ => Pixels::ZERO,
        };
        Self {
            padding_top: paddings.top,
            padding_bottom: paddings.bottom,
            border_bottom,
        }
    }
}

fn hsla_rgb(color: Hsla) -> u32 {
    let color = color.to_rgb();
    let channel = |value: f32| (value.clamp(0., 1.) * 255.).round() as u32;
    (channel(color.r) << 16) | (channel(color.g) << 8) | channel(color.b)
}

fn rgb_hsla(color: u32) -> Hsla {
    rgb(color).into()
}

/// A small warning mark: the palette's warning fill with a canvas "!".
pub fn warning_glyph(p: Palette) -> Div {
    div()
        .size(appearance::ui_size(14.))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(p.warning))
        .flex()
        .items_center()
        .justify_center()
        .text_size(appearance::ui_text(10.))
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(p.canvas))
        .child("!")
}

/// A row whose field does not hold `#rrggbb`: a square with a cross, so the
/// cue differs from the round readability glyph in shape, not only in color.
/// The cross is the stroke-drawn `close` icon at the square's own size: its
/// strokes cross whole pixels on the diagonals, so about as much of its ink
/// reaches the 4.5:1 floor as of the readability `!`'s stem, where a text
/// `×` is all antialiased diagonals.
fn invalid_glyph(p: Palette) -> Div {
    div()
        .size(appearance::ui_size(14.))
        .flex_shrink_0()
        .rounded(px(3.))
        .bg(rgb(p.removed))
        .child(
            svg()
                .debug_selector(|| "theme-token-invalid-cross".into())
                .path("icons/close.svg")
                .size(appearance::ui_size(14.))
                .text_color(rgb(p.canvas)),
        )
}

/// "My Nord", then "My Nord 2", … — the first name the store accepts.
pub fn default_theme_name(base: ThemeChoice, customs: &[CustomTheme]) -> String {
    let stem = format!("My {}", base.label());
    (1..=MAX_CUSTOM_THEMES + 1)
        .map(|n| {
            if n == 1 {
                stem.clone()
            } else {
                format!("{stem} {n}")
            }
        })
        .find(|name| custom::validate_theme_name(name, customs, None).is_ok())
        .unwrap_or(stem)
}

/// The written path for an export notice. A destination can be arbitrarily
/// deep, and the card's message is one line of prose, so this clamps the path
/// from the front: the file name the user just chose is what they are looking
/// for, and the leading ellipsis says the folders above it were dropped.
pub fn written_path_text(path: &Path) -> String {
    let text = path.display().to_string();
    let characters = text.chars().count();
    if characters <= custom::MAX_MESSAGE_FRAGMENT_CHARS {
        return text;
    }
    // Starts between whole grapheme clusters.
    let start = text
        .char_indices()
        .nth(characters - custom::MAX_MESSAGE_FRAGMENT_CHARS)
        .map_or(0, |(index, _)| text_cut::ceil_cluster(&text, index));
    format!("…{}", &text[start..])
}

/// Focus `pressed`, the Your themes button whose action starts, unless it
/// holds focus already: focus stays where the person acted, as a dialog's
/// close gives focus back to its opener (decided 2026-11-12), and the kit's
/// Button takes none from a pointer press. A button its action disables
/// keeps the focus it holds (the kit `Button::track_focus` patch), so the
/// button holds it again once the action has finished, without a ring when
/// the pointer pressed it, since nothing the chooser or the alert does marks
/// keyboard focus but a key in the window.
pub fn focus_pressed(pressed: &FocusHandle, window: &mut Window, cx: &mut App) {
    if !pressed.is_focused(window) {
        window.focus(pressed, cx);
    }
}

/// Read a chosen theme document with the preference store's bounded reader: a
/// regular file, no symbolic link as the final component, at most 64 KiB, and
/// one descriptor for the check and the read. Its refusals are translated here
/// so the card names the problem in the terms the user chose the file in.
pub fn read_theme_document(path: &Path) -> Result<Vec<u8>, String> {
    const LIMIT_KIB: usize = custom::MAX_THEME_DOCUMENT_BYTES / 1024;
    preferences::read_store(path, custom::MAX_THEME_DOCUMENT_BYTES as u64).map_err(|error| {
        // Only for the message: the bytes never came through this second look.
        let metadata = std::fs::symlink_metadata(path).ok();
        let kind = metadata.as_ref().map(|metadata| metadata.file_type());
        let oversized = metadata
            .as_ref()
            .is_some_and(|metadata| metadata.len() > custom::MAX_THEME_DOCUMENT_BYTES as u64);
        match kind {
            Some(kind) if kind.is_symlink() => {
                "A theme file must be a regular file; this one is a symbolic link.".into()
            }
            Some(kind) if kind.is_dir() => {
                "A theme file must be a regular file; this one is a folder.".into()
            }
            Some(_) if oversized => {
                format!(
                    "This theme file is larger than {LIMIT_KIB} KiB, the most GitTurtle imports."
                )
            }
            Some(kind) if !kind.is_file() => "A theme file must be a regular file.".into(),
            _ => format!("Could not read the theme file: {error}."),
        }
    })
}

/// The built-in the active theme derives from: itself, or a custom theme's base.
pub fn active_base(host: &dyn ThemeEditorSync) -> ThemeChoice {
    let effective = host.effective_theme();
    let custom_themes = host.custom_themes();
    match effective.selection {
        ThemeSelection::BuiltIn(choice) => choice,
        ThemeSelection::Custom(id) => custom_themes
            .iter()
            .find(|theme| theme.id == id)
            .map_or_else(ThemeChoice::default, |theme| theme.base),
        // The Omarchy theme has no base: the built-in of its lightness stands in.
        ThemeSelection::Omarchy => custom::fallback_base(effective.palette),
    }
}

/// Open the editor for a new theme (`None`) or the saved theme `editing`.
pub fn open_theme_editor(
    host: &Rc<dyn ThemeEditorHost>,
    editing: Option<u32>,
    window: &mut Window,
    cx: &mut App,
) {
    let mut sync = HostSync(host, cx);
    open_theme_editor_with(&mut sync, host, editing, window);
}

/// Open the editor using explicit synchronous host access `sync` alongside
/// async `host`.
pub fn open_theme_editor_with(
    sync: &mut dyn ThemeEditorSync,
    host: &Rc<dyn ThemeEditorHost>,
    editing: Option<u32>,
    window: &mut Window,
) {
    // The open's trace starts here, before the form is built.
    let started = trace_stamp();
    let mut blocked = false;
    sync.with_state(&mut |state, _| {
        blocked = state.form.is_some() || state.save_pending();
    });
    if blocked {
        return;
    }
    let customs = sync.custom_themes();
    let (name, base, palette) = match editing {
        Some(id) => {
            let Some(theme) = customs.iter().find(|theme| theme.id == id) else {
                return;
            };
            (theme.name.clone(), theme.base, theme.palette)
        }
        None => {
            if customs.len() >= MAX_CUSTOM_THEMES {
                sync.with_state_mut(&mut |state, _| {
                    state.error = Some(format!(
                        "Up to {MAX_CUSTOM_THEMES} custom themes can be saved. Delete one before adding another."
                    ));
                });
                sync.notify_settings_page();
                return;
            }
            let base = active_base(sync);
            (default_theme_name(base, &customs), base, base.palette())
        }
    };
    let ring = sync.focus_ring();
    let owner = Rc::clone(host);
    let form = sync.app_cx().new(|cx| {
        ThemeForm::new(
            owner, editing, name, base, palette, customs, ring, window, cx,
        )
    });
    let mut opener: Option<FocusHandle> = None;
    sync.with_state_mut(&mut |state, cx| {
        state.form = Some(form.clone());
        state.error = None;
        state.notice = None;
        state.imported = None;
        opener = editing.map(|id| state.action_focus(id, 0, cx));
        state.opened_from = Some(editing);
    });
    let opener = match opener {
        Some(opener) => opener,
        None => sync.page_focus("custom-themes-new"),
    };
    preview_theme_draft_with(sync, host, palette, started, window);
    let cx = sync.app_cx();
    let focus = form.read(cx).name.read(cx).focus_handle(cx);
    let focus_form = form.downgrade();
    // The dialog's close gives focus back to the focus it opened with,
    // which is the control that opened it: a press on New theme… or
    // Edit… focuses neither, and the close gave focus back to the page's
    // first control, Follow system appearance, scrolled out of view
    // (QA-110, found outside the checks, 5).
    focus_pressed(&opener, window, cx);
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        let viewport = window.viewport_size();
        let wide = viewport.width >= appearance::ui_size(1060.);
        // The rows scale with the interface text size, so the content
        // width scales, and the chrome is what the panel draws around
        // it: its side padding, which the kit sizes for a ghost Button's
        // pull and ring (16 px at 13 pt, 17 px at 18 pt:
        // `dialog_ghost_room`), and the token column's track,
        // which stays. The longest description then keeps its clearance
        // from the warning slot at every size, like the scaled breakpoint
        // above (1,000 and 648 px at 13 pt).
        let content = appearance::ui_size(if wide { 952. } else { 600. });
        let padding = gpui_kit::component::dialog::dialog_side_padding(window, cx);
        let width = (padding * 2. + Scrollbar::width() + content)
            .min(viewport.width - px(32.))
            .max(px(320.));
        let submit = form.clone();
        let cancel = form.clone();
        let title = if form.read(cx).editing.is_some() {
            "Edit theme"
        } else {
            "New theme"
        };
        // The footer is the form's last row, inside its height cap, so a
        // footer that grows (a wrapped save error) takes its room from the
        // scrolling body and never moves the panel's edge. The alert's own
        // footer slot stays empty, since without one it adds an OK button,
        // and the alert's bottom padding is zero. The dialog clips its
        // body to the body's bounds, so the footer keeps the focus ring's
        // room under its buttons inside them, and the alert's gap above
        // the empty slot gives the room back: the buttons keep the
        // panel's 16 px padding under them (`DIALOG_FOOTER_GAP`).
        let room = appearance::button_ring_room(cx);
        dialog
            .title(title)
            .width(width)
            .gap(DIALOG_FOOTER_GAP - room)
            .pb_0()
            .child(form.clone())
            .footer(div())
            .on_ok(move |_, window, cx| {
                submit.update(cx, |form, cx| form.submit(window, cx));
                false
            })
            .on_cancel(move |_, window, cx| cancel.update(cx, |form, cx| form.cancel(window, cx)))
    });
    window.refresh();
    window.on_next_frame(move |window, cx| {
        if focus_form
            .upgrade()
            .is_some_and(|form| form.read(cx).visible)
        {
            focus.focus(window, cx);
        }
    });
}

/// Show `draft` in the whole window. The first draft of a frame applies
/// here, as a Settings switch does, so the render the keystroke itself
/// triggers already shows it instead of the old theme; later drafts in the
/// same frame (a picker drag, a burst of edits) replace it and apply once
/// from the next frame callback. No worker job is involved.
///
/// `started` is the edit's or the open's handler entry. The first of a
/// burst is kept for the root render, whose probe ends
/// `gitturtle.theme_edit_frame_ms` in the paint of the next draw; later edits
/// join the burst.
pub fn preview_theme_draft(
    host: &Rc<dyn ThemeEditorHost>,
    draft: Palette,
    started: Option<Instant>,
    window: &mut Window,
    cx: &mut App,
) {
    let mut sync = HostSync(host, cx);
    preview_theme_draft_with(&mut sync, host, draft, started, window);
}

fn preview_theme_draft_with(
    sync: &mut dyn ThemeEditorSync,
    host: &Rc<dyn ThemeEditorHost>,
    draft: Palette,
    started: Option<Instant>,
    window: &mut Window,
) {
    let mut should_apply_now = false;
    let mut should_schedule = false;
    sync.with_state_mut(&mut |state, _| {
        if state.form.is_none() {
            return;
        }
        if let Some(started) = started {
            state.edit_started.get_or_insert(started);
        }
        state.preview = Some(draft);
        if state.preview_scheduled {
            state.preview_dirty = true;
            return;
        }
        state.preview_scheduled = true;
        state.preview_dirty = false;
        should_apply_now = true;
        should_schedule = true;
    });
    if !should_apply_now {
        return;
    }
    sync.apply_appearance(window);
    #[cfg(any(test, feature = "test-support"))]
    sync.with_state_mut(&mut |state, _| {
        state.preview_applications += 1;
    });
    if should_schedule {
        let owner = Rc::clone(host);
        window.on_next_frame(move |window, cx| {
            let mut apply_dirty = false;
            owner.with_state_mut(cx, &mut |state, _| {
                state.preview_scheduled = false;
                let dirty = std::mem::take(&mut state.preview_dirty);
                if dirty && state.preview.is_some() {
                    apply_dirty = true;
                }
            });
            if apply_dirty {
                owner.apply_appearance(window, cx);
                #[cfg(any(test, feature = "test-support"))]
                owner.with_state_mut(cx, &mut |state, _| {
                    state.preview_applications += 1;
                });
            }
        });
    }
}

pub fn tab_theme_rows(
    host: &Rc<dyn ThemeEditorHost>,
    forward: bool,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let mut sync = HostSync(host, cx);
    tab_theme_rows_with(&mut sync, forward, window)
}

pub fn tab_theme_rows_with(
    sync: &mut dyn ThemeEditorSync,
    forward: bool,
    window: &mut Window,
) -> bool {
    let custom_themes = sync.custom_themes();
    let count = custom_themes.len();
    // A dialog or menu owns Tab while it is open.
    if count == 0 || gpui_kit::base::active_focus_trap(window, sync.app_cx()).is_some() {
        return false;
    }
    let focused = window.focused(sync.app_cx());
    let mut from: Option<(usize, FocusHandle)> = None;
    let mut scrolled_out = false;
    sync.with_state(&mut |state, app_cx| {
        from = state.focused_row(&custom_themes, window, app_cx);
        if let Some(ref found) = from {
            scrolled_out = state.focus_scrolled_out(&custom_themes, found, window, app_cx);
        }
    });
    if let Some(ref from_row) = from
        && scrolled_out
    {
        sync.with_state(&mut |state, _| {
            state
                .rows_scroll()
                .scroll_to_item(from_row.0, ScrollStrategy::Nearest);
            state.request_row_focus(from_row.0, RowFocus::Step(forward));
        });
        sync.notify_settings_page();
        return true;
    }
    let from = from.map(|(row, _)| row);
    if forward {
        window.focus_next(sync.app_cx());
    } else {
        window.focus_prev(sync.app_cx());
    }
    let mut to: Option<usize> = None;
    sync.with_state(&mut |state, app_cx| {
        to = state
            .focused_row(&custom_themes, window, app_cx)
            .map(|(row, _)| row);
    });
    let target = match (from, to) {
        (Some(from), Some(to))
            if from == to || (forward && to == from + 1) || (!forward && from == to + 1) =>
        {
            return true;
        }
        (Some(from), _) if forward && from + 1 < count => (from + 1, 0),
        (Some(from), _) if !forward && from > 0 => (from - 1, 2),
        (Some(_), _) => return true,
        (None, Some(to)) if forward && to != 0 => (0, 0),
        (None, Some(to)) if !forward && to + 1 != count => (count - 1, 2),
        (None, _) => return true,
    };
    if let Some(focused) = focused {
        focused.focus(window, sync.app_cx());
    }
    sync.with_state(&mut |state, _| {
        state
            .rows_scroll()
            .scroll_to_item(target.0, ScrollStrategy::Nearest);
        state.request_row_focus(target.0, RowFocus::Action(target.1));
    });
    sync.notify_settings_page();
    true
}

/// Drop the draft and re-apply the saved selection.
pub fn close_theme_editor(host: &Rc<dyn ThemeEditorHost>, window: &mut Window, cx: &mut App) {
    let mut sync = HostSync(host, cx);
    close_theme_editor_with(&mut sync, window);
}

/// Drop the draft and re-apply the saved selection using synchronous host
/// access `sync`.
pub fn close_theme_editor_with(sync: &mut dyn ThemeEditorSync, window: &mut Window) {
    sync.with_state_mut(&mut |state, _| {
        state.form = None;
        state.preview = None;
    });
    reveal_theme_editor_opener_with(sync);
    sync.apply_appearance(window);
}

/// The editor is closing, and its close gives focus back to the control
/// that opened it (`open_theme_editor`), or, after a new theme's Save,
/// to the saved theme's Edit… (`finish_custom_theme_save` sets
/// `opened_from` to it): the Settings page reveals that control with its
/// ring's room in the first frame after the close, whatever closed the
/// editor, a pointer press on Save or Cancel included, and a theme's row
/// comes into the list's view, so a window resized while the editor was
/// open still shows the control focus lands on.
fn reveal_theme_editor_opener_with(sync: &mut dyn ThemeEditorSync) {
    let custom_themes = sync.custom_themes();
    let mut revealed = false;
    sync.with_state_mut(&mut |state, _| {
        let Some(editing) = state.opened_from.take() else {
            return;
        };
        revealed = true;
        state.page().reveal_next_focus();
        if let Some(row) =
            editing.and_then(|id| custom_themes.iter().position(|theme| theme.id == id))
        {
            // The row reveals itself, in the list and in the page, once per
            // focus change; the one before the editor opened may have been
            // this same action.
            state.revealed_row.borrow_mut().take();
            state
                .rows_scroll()
                .scroll_to_item(row, ScrollStrategy::Nearest);
        }
    });
    if revealed {
        sync.notify_settings_page();
    }
}

/// Submit the editor's theme. Errors are returned to the form, which shows
/// them beside Save.
fn save_theme_from_editor(
    host: &Rc<dyn ThemeEditorHost>,
    theme: CustomTheme,
    editing: Option<u32>,
    form: WeakEntity<ThemeForm>,
    window: &mut Window,
    cx: &mut App,
) -> Result<(), String> {
    let mut pending = false;
    host.with_state(cx, &mut |state, _| {
        pending = state.save_pending();
    });
    if pending {
        return Err("Wait for the current theme save to finish.".into());
    }
    let custom_themes = host.custom_themes(cx);
    custom::validate_theme_name(&theme.name, &custom_themes, editing)?;
    let mut themes = custom_themes;
    let id = match editing {
        Some(id) => {
            let Some(slot) = themes.iter_mut().find(|saved| saved.id == id) else {
                return Err("This theme no longer exists. Cancel to close the editor.".into());
            };
            *slot = CustomTheme { id, ..theme };
            id
        }
        None => {
            if themes.len() >= MAX_CUSTOM_THEMES {
                return Err(format!(
                    "Up to {MAX_CUSTOM_THEMES} custom themes can be saved. Delete one before adding another."
                ));
            }
            let Some(id) = custom::next_custom_theme_id(&themes) else {
                return Err("No theme id is available. Delete a theme and try again.".into());
            };
            themes.push(CustomTheme { id, ..theme });
            id
        }
    };
    submit_custom_themes(host, themes, SaveOutcome::Edited { id, form }, window, cx);
    Ok(())
}

/// Ask before deleting a saved theme, naming it and what happens when it is
/// active. The alert opens with Cancel focused and routes Return by focus,
/// so Return never deletes from Cancel or from the alert itself.
///
/// The toolkit focuses the alert's host when it opens, which keeps Tab and
/// Escape inside the alert. Cancel is the host's first tab stop, but
/// `focus_next` walks the last drawn frame, and GPUI runs frame callbacks
/// before that frame's draw: a callback registered here would run before
/// the alert was ever drawn and send focus to the page behind it. The
/// builder runs while the alert is drawn, so the move to Cancel is
/// registered there, once, and runs after the first frame that contains it.
pub fn confirm_delete_theme(
    host: &Rc<dyn ThemeEditorHost>,
    id: u32,
    window: &mut Window,
    cx: &mut App,
) {
    let mut sync = HostSync(host, cx);
    confirm_delete_theme_with(&mut sync, host, id, window);
}

pub fn confirm_delete_theme_with(
    sync: &mut dyn ThemeEditorSync,
    host: &Rc<dyn ThemeEditorHost>,
    id: u32,
    window: &mut Window,
) {
    let mut pending = false;
    sync.with_state(&mut |state, _| {
        pending = state.save_pending();
    });
    if pending {
        return;
    }
    let customs = sync.custom_themes();
    let Some(theme) = customs.iter().find(|theme| theme.id == id) else {
        return;
    };
    let title = format!("Delete “{}”?", theme.name);
    let (current_selection, _) = sync.settings_theme();
    let explanation = if current_selection == ThemeSelection::Custom(id) {
        format!(
            "“{}” is your current theme. Deleting it switches to its base, {}. Other themes and settings are kept.",
            theme.name,
            theme.base.label()
        )
    } else {
        format!(
            "“{}” is removed from your themes. Other themes and settings are kept.",
            theme.name
        )
    };
    // The alert gives focus back to Delete…, which a press focuses
    // first, as its close and a delete the store refuses leave it
    // (decided 2026-11-12).
    let mut delete_action = None;
    sync.with_state(&mut |state, app_cx| {
        delete_action = Some(state.action_focus(id, 2, app_cx));
    });
    let cx = sync.app_cx();
    if let Some(delete_action) = delete_action {
        focus_pressed(&delete_action, window, cx);
    }
    let owner = Rc::clone(host);
    let previous = window.focused(cx);
    let cancel_focus = cx.focus_handle();
    let delete_focus = cx.focus_handle();
    let focus_cancel = std::rc::Rc::new(std::cell::Cell::new(true));
    window.open_alert_dialog(cx, move |dialog, window, _| {
        if focus_cancel.replace(false) {
            let (cancel, delete) = (cancel_focus.clone(), delete_focus.clone());
            window.on_next_frame(move |window, cx| {
                if window.has_active_dialog(cx)
                    && !cancel.contains_focused(window, cx)
                    && !delete.contains_focused(window, cx)
                {
                    // From the wrapper, the next tab stop is its button.
                    cancel.focus(window, cx);
                    window.focus_next(cx);
                }
            });
        }
        let route_owner = Rc::clone(&owner);
        let click_owner = Rc::clone(&owner);
        let (route_previous, click_previous) = (previous.clone(), previous.clone());
        let (cancel_focus, delete_focus) = (cancel_focus.clone(), delete_focus.clone());
        let (route_cancel, route_delete) = (cancel_focus.clone(), delete_focus.clone());
        dialog
            .kind(DialogKind::Alert)
            .max_h(appearance::dialog_max_height(
                window,
                status_bar_top(window),
            ))
            .title(title.clone())
            .child(native_accessibility::text(
                "delete-theme-consequences",
                explanation.clone(),
            ))
            .footer(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    // Return is the dialog's Confirm; it activates the
                    // focused button and does nothing anywhere else.
                    .on_action(move |_: &Confirm, window, cx| {
                        if route_cancel.contains_focused(window, cx) {
                            window.close_dialog(cx);
                        } else if route_delete.contains_focused(window, cx) {
                            window.close_dialog(cx);
                            delete_custom_theme(
                                &route_owner,
                                id,
                                route_previous.clone(),
                                window,
                                cx,
                            );
                        }
                    })
                    .child(
                        div().track_focus(&cancel_focus).child(
                            button("delete-theme-cancel", "Cancel", "", false)
                                .secondary()
                                .debug_selector(|| "delete-theme-cancel".into())
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        ),
                    )
                    .child(
                        div().track_focus(&delete_focus).child(
                            button("delete-theme-confirm", "Delete theme", "", false)
                                .danger()
                                .debug_selector(|| "delete-theme-confirm".into())
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    delete_custom_theme(
                                        &click_owner,
                                        id,
                                        click_previous.clone(),
                                        window,
                                        cx,
                                    );
                                }),
                        ),
                    ),
            )
            // Return with focus on the alert itself neither deletes nor closes.
            .on_ok(|_, _, _| false)
    });
}

/// After a delete, New theme… takes keyboard focus. The host's render
/// calls this while a frame is drawn, and the move is registered only once
/// that frame shows the card without the row and with its actions enabled,
/// so `focus_next` from the card walks that frame whatever the store's reply
/// timing. The row's Delete… was disabled while the delete was pending and
/// held no focus node, so the modal focus repair may already have given the
/// lost focus to the page; that, the restored handle, the card, no focus or
/// a detached focus all count as where the delete left it. A control the
/// user chose meanwhile keeps focus.
pub fn return_focus_after_delete(
    host: &Rc<dyn ThemeEditorHost>,
    window: &mut Window,
    cx: &mut App,
) {
    let mut sync = HostSync(host, cx);
    return_focus_after_delete_with(&mut sync, host, window);
}

pub fn return_focus_after_delete_with(
    sync: &mut dyn ThemeEditorSync,
    host: &Rc<dyn ThemeEditorHost>,
    window: &mut Window,
) {
    let mut restored: Option<Option<FocusHandle>> = None;
    let mut card: Option<FocusHandle> = None;
    sync.with_state_mut(&mut |state, app_cx| {
        if state.save_pending() {
            return;
        }
        if let Some(DeleteFocus { restored: handle }) = state.focus_after_delete.take() {
            restored = Some(handle);
            card = Some(state.card_focus(app_cx));
        }
    });
    let (Some(restored), Some(card)) = (restored, card) else {
        return;
    };
    if !sync.on_settings_page() {
        return;
    }
    let owner = Rc::clone(host);
    window.on_next_frame(move |window, cx| {
        let app_focus = owner.app_focus(cx);
        let left_by_delete = window.context_stack().is_empty()
            || window.focused(cx).is_none_or(|focused| {
                Some(&focused) == restored.as_ref() || focused == app_focus || focused == card
            });
        if left_by_delete && owner.on_settings_page(cx) && !window.has_active_dialog(cx) {
            card.focus(window, cx);
            window.focus_next(cx);
        }
    });
}

/// Remove a saved theme. When it is the selection, its base is selected and
/// applied once the store confirms the removal. `previous` is the focus the
/// confirmation restores; when it goes with the row, New theme… takes it.
pub fn delete_custom_theme(
    host: &Rc<dyn ThemeEditorHost>,
    id: u32,
    previous: Option<FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) {
    let mut sync = HostSync(host, cx);
    delete_custom_theme_with(&mut sync, host, id, previous, window);
}

pub fn delete_custom_theme_with(
    sync: &mut dyn ThemeEditorSync,
    host: &Rc<dyn ThemeEditorHost>,
    id: u32,
    previous: Option<FocusHandle>,
    window: &mut Window,
) {
    let mut pending = false;
    sync.with_state(&mut |state, _| {
        pending = state.save_pending();
    });
    if pending {
        return;
    }
    let customs = sync.custom_themes();
    let Some(base) = customs
        .iter()
        .find(|theme| theme.id == id)
        .map(|theme| theme.base)
    else {
        return;
    };
    sync.with_state_mut(&mut |state, _| {
        state.error = None;
        state.notice = None;
        state.imported = None;
    });
    let themes = customs.into_iter().filter(|theme| theme.id != id).collect();
    submit_custom_themes_with(
        sync,
        host,
        themes,
        SaveOutcome::Deleted { id, base, previous },
        window,
    );
}

fn theme_transfer_busy(state: &State) -> bool {
    state.transfer_pending || state.save_pending()
}

/// Export a saved theme to a JSON document the user places with the native
/// save dialog. The document is built here, but the write runs on the
/// preference executor through temp-and-rename, so the UI thread never
/// touches the file system and a refused destination leaves nothing
/// behind. Cancelling the dialog is quiet.
pub fn export_custom_theme(
    host: &Rc<dyn ThemeEditorHost>,
    id: u32,
    window: &mut Window,
    cx: &mut App,
) {
    let mut sync = HostSync(host, cx);
    export_custom_theme_with(&mut sync, host, id, window);
}

pub fn export_custom_theme_with(
    sync: &mut dyn ThemeEditorSync,
    host: &Rc<dyn ThemeEditorHost>,
    id: u32,
    window: &mut Window,
) {
    let mut busy = false;
    sync.with_state(&mut |state, _| {
        busy = theme_transfer_busy(state);
    });
    if busy {
        return;
    }
    let customs = sync.custom_themes();
    let Some(theme) = customs.iter().find(|theme| theme.id == id) else {
        return;
    };
    let name = theme.name.clone();
    let bytes = theme.to_document();
    let suggested = theme.suggested_file_name();
    // Export… keeps focus through the chooser and holds it once the
    // export finishes (decided 2026-11-12).
    let mut export_focus = None;
    sync.with_state(&mut |state, app_cx| {
        export_focus = Some(state.action_focus(id, 1, app_cx));
    });
    if let Some(export_focus) = export_focus {
        focus_pressed(&export_focus, window, sync.app_cx());
    }
    let response = sync.prompt_new_theme_path(suggested, window);
    sync.with_state_mut(&mut |state, _| {
        state.transfer_pending = true;
        state.error = None;
        state.notice = None;
        state.imported = None;
    });
    sync.notify_settings_page();
    let owner = Rc::clone(host);
    window
        .spawn(sync.app_cx(), async move |cx| {
            let outcome: Result<Option<String>, String> = async {
                let Some(destination) = response.await? else {
                    return Ok(None);
                };
                let document = destination.clone();
                let Ok(job) = cx.update(|_, cx| owner.run_export_job(document, bytes, cx)) else {
                    return Ok(None);
                };
                match job.await {
                    Ok(Ok(())) => Ok(Some(format!(
                        "Exported “{name}” to {}.",
                        written_path_text(&destination)
                    ))),
                    Ok(Err(error)) => Err(format!("Could not export “{name}”: {error:#}")),
                    Err(()) => Err(format!(
                        "Could not export “{name}”: the settings writer stopped before reporting a result."
                    )),
                }
            }
            .await;
            let _ = cx.update(|_, cx| {
                owner.with_state_mut(cx, &mut |state, _| {
                    state.transfer_pending = false;
                    match &outcome {
                        Ok(Some(notice)) => state.notice = Some(notice.clone()),
                        Ok(None) => {}
                        Err(error) => state.error = Some(error.clone()),
                    }
                });
                owner.notify_settings_page(cx);
            });
        })
        .detach();
}

/// Import a theme document the user chooses with the native open dialog.
/// The bounded read, the parse and the document's own validation run on the
/// preference executor; the UI thread only resolves the name against the
/// saved themes, checks the bound and submits the save. Cancelling the
/// dialog is quiet, and a refused document changes nothing.
pub fn import_custom_theme(host: &Rc<dyn ThemeEditorHost>, window: &mut Window, cx: &mut App) {
    let mut sync = HostSync(host, cx);
    import_custom_theme_with(&mut sync, host, window);
}

pub fn import_custom_theme_with(
    sync: &mut dyn ThemeEditorSync,
    host: &Rc<dyn ThemeEditorHost>,
    window: &mut Window,
) {
    let mut busy = false;
    sync.with_state(&mut |state, _| {
        busy = theme_transfer_busy(state);
    });
    if busy {
        return;
    }
    // Import… keeps focus through the chooser and holds it once the
    // import finishes (decided 2026-11-12).
    let import_focus = sync.page_focus("custom-themes-import");
    focus_pressed(&import_focus, window, sync.app_cx());
    let response = sync.prompt_import_theme_path(window);
    sync.with_state_mut(&mut |state, _| {
        state.transfer_pending = true;
        state.error = None;
        state.notice = None;
        state.imported = None;
    });
    sync.notify_settings_page();
    let owner = Rc::clone(host);
    window
        .spawn(sync.app_cx(), async move |cx| {
            let outcome: Result<Option<ImportedTheme>, String> = async {
                let Some(path) = response.await? else {
                    return Ok(None);
                };
                let Ok(job) = cx.update(|_, cx| owner.run_import_job(path, cx)) else {
                    return Ok(None);
                };
                match job.await {
                    Ok(Ok(Ok(imported))) => Ok(Some(imported)),
                    // The document's own refusal already names the problem.
                    Ok(Ok(Err(refusal))) => Err(refusal),
                    // The job itself always answers `Ok`; the executor answers
                    // for it when its queue is full or the job panicked
                    // (`SerialExecutor::submit`).
                    Ok(Err(error)) => Err(format!("Could not read the theme file: {error:#}")),
                    Err(()) => Err(
                        "Could not read the theme file: the settings writer stopped before reporting a result."
                            .into(),
                    ),
                }
            }
            .await;
            let _ = cx.update(|window, cx| {
                owner.with_state_mut(cx, &mut |state, _| {
                    state.transfer_pending = false;
                });
                match outcome {
                    Ok(Some(imported)) => add_imported_theme(&owner, imported, window, cx),
                    Ok(None) => {}
                    Err(error) => {
                        owner.with_state_mut(cx, &mut |state, _| {
                            state.error = Some(error.clone());
                        });
                    }
                }
                owner.notify_settings_page(cx);
            });
        })
        .detach();
}

/// Give a parsed document a free name and an id and save it. A collision
/// with a saved theme or a built-in label becomes "`<name>` (imported)", the
/// 32-theme bound refuses the import with the bound, and the saved theme is
/// highlighted rather than applied.
fn add_imported_theme(
    host: &Rc<dyn ThemeEditorHost>,
    imported: ImportedTheme,
    window: &mut Window,
    cx: &mut App,
) {
    // A race guard: Import… is disabled at the bound, and every card
    // action waits while the dialog and the read run
    // (`theme_transfer_busy`), so only a list that reached the bound
    // between the click and this handler gets here. It keeps the import's
    // own sentence rather than the store's refusal of a 33rd theme.
    let customs = host.custom_themes(cx);
    if customs.len() >= MAX_CUSTOM_THEMES {
        host.with_state_mut(cx, &mut |state, _| {
            state.error = Some(format!(
                "Up to {MAX_CUSTOM_THEMES} custom themes can be saved. Delete one before importing another."
            ));
        });
        return;
    }
    let name = match custom::import_name(&imported.name, &customs) {
        Ok(name) => name,
        Err(error) => {
            host.with_state_mut(cx, &mut |state, _| {
                state.error = Some(error.clone());
            });
            return;
        }
    };
    let Some(id) = custom::next_custom_theme_id(&customs) else {
        host.with_state_mut(cx, &mut |state, _| {
            state.error = Some("No theme id is available. Delete a theme and import again.".into());
        });
        return;
    };
    // The notice quotes up to three document strings — both names and an
    // unknown base — each clamped like a document fragment and sharing
    // the card's two-line budget, so at 128 bytes a name the base
    // substitution after it is still told. The row above carries the
    // imported theme's full name and its resolved base.
    let notice = custom::import_notice(
        &name,
        &imported.name,
        imported.unknown_base.as_deref(),
        imported.base,
    );
    let mut themes = customs;
    themes.push(CustomTheme {
        name,
        ..imported.into_theme(id)
    });
    submit_custom_themes(
        host,
        themes,
        SaveOutcome::Imported { id, notice },
        window,
        cx,
    );
}

fn submit_custom_themes(
    host: &Rc<dyn ThemeEditorHost>,
    themes: Vec<CustomTheme>,
    outcome: SaveOutcome,
    window: &mut Window,
    cx: &mut App,
) {
    let mut sync = HostSync(host, cx);
    submit_custom_themes_with(&mut sync, host, themes, outcome, window);
}

fn submit_custom_themes_with(
    sync: &mut dyn ThemeEditorSync,
    host: &Rc<dyn ThemeEditorHost>,
    themes: Vec<CustomTheme>,
    outcome: SaveOutcome,
    window: &mut Window,
) {
    sync.with_state_mut(&mut |state, _| {
        state.pending_saves += 1;
    });
    let response = sync.run_save_custom_themes(themes);
    let owner = Rc::clone(host);
    window
        .spawn(sync.app_cx(), async move |cx| {
            let result = response.await.unwrap_or_else(|()| {
                Err(anyhow::anyhow!(
                    "The settings writer stopped before reporting a result"
                ))
            });
            let _ = cx.update(|window, cx| {
                finish_custom_theme_save(&owner, result, outcome, window, cx);
            });
        })
        .detach();
    sync.notify_settings_page();
}

fn finish_custom_theme_save(
    host: &Rc<dyn ThemeEditorHost>,
    result: anyhow::Result<Vec<CustomTheme>>,
    outcome: SaveOutcome,
    window: &mut Window,
    cx: &mut App,
) {
    host.with_state_mut(cx, &mut |state, _| {
        state.pending_saves = state.pending_saves.saturating_sub(1);
    });
    match (result, outcome) {
        (Ok(themes), SaveOutcome::Edited { id, form }) => {
            host.set_custom_themes(themes, cx);
            let _ = form.update(cx, |form, cx| {
                form.pending = false;
                form.visible = false;
                cx.notify();
            });
            let mut is_current_form = false;
            let mut saved_new_id: Option<u32> = None;
            let mut edit_focus: Option<FocusHandle> = None;
            host.with_state_mut(cx, &mut |state, app_cx| {
                if state
                    .form
                    .as_ref()
                    .is_some_and(|open| open.entity_id() == form.entity_id())
                {
                    is_current_form = true;
                    state.form = None;
                    state.preview = None;
                    // A new theme's Save gives focus to the saved theme's
                    // Edit…, not back to New theme…: one spoken result that
                    // names what was saved, and never a disabled control,
                    // which New theme… is once the save reaches
                    // `MAX_CUSTOM_THEMES` (decided 2026-11-10). The close
                    // gives focus back to New theme… first, which recorded
                    // it as the dialog opened.
                    let saved = (state.opened_from == Some(None)).then_some(id);
                    if saved.is_some() {
                        state.opened_from = Some(saved);
                    }
                    saved_new_id = saved;
                    if let Some(saved_id) = saved {
                        edit_focus = Some(state.action_focus(saved_id, 0, app_cx));
                    }
                }
            });
            if is_current_form {
                reveal_theme_editor_opener_with(&mut HostSync(host, cx));
                window.close_dialog(cx);
                if saved_new_id.is_some()
                    && let Some(edit_focus) = edit_focus
                {
                    window.focus(&edit_focus, cx);
                }
            }
            // The window keeps what the editor showed: the saved theme is selected.
            host.set_settings_theme(ThemeSelection::Custom(id), false, window, cx);
            host.apply_appearance(window, cx);
            host.save_preferences(window, cx);
        }
        (Err(error), SaveOutcome::Edited { form, .. }) => {
            // The dialog, draft and preview stay; Save can be retried.
            let _ = form.update(cx, |form, cx| {
                form.pending = false;
                form.error = Some(format!("Could not save the theme: {error:#}"));
                cx.notify();
            });
        }
        (Ok(themes), SaveOutcome::Imported { id, notice }) => {
            // An import that fills the last place disables Import…, so
            // focus it still holds goes to the imported theme's Edit…,
            // which names what was imported, as a new theme's Save gives
            // focus to the saved theme, rather than resting on a disabled
            // control (decided 2026-11-14). Focus the person moved
            // meanwhile stays where they put it. A row's action that
            // gains focus brings its row into the list's view and the
            // page's (`State::reveal_focused_row`), the new row included.
            let filled = themes.len() >= MAX_CUSTOM_THEMES
                && host
                    .page_focus("custom-themes-import", cx)
                    .is_focused(window);
            // Added and highlighted, not applied: the window keeps its theme.
            host.set_custom_themes(themes, cx);
            let mut edit_focus = None;
            host.with_state_mut(cx, &mut |state, app_cx| {
                state.error = None;
                state.notice = Some(notice.clone());
                state.imported = Some(id);
                if filled {
                    edit_focus = Some(state.action_focus(id, 0, app_cx));
                }
            });
            if let Some(edit_focus) = edit_focus {
                window.focus(&edit_focus, cx);
            }
        }
        (Err(error), SaveOutcome::Imported { .. }) => {
            host.with_state_mut(cx, &mut |state, _| {
                state.error = Some(format!("Could not save the imported theme: {error:#}"));
            });
        }
        (Ok(themes), SaveOutcome::Deleted { id, base, previous }) => {
            host.set_custom_themes(themes, cx);
            host.with_state_mut(cx, &mut |state, _| {
                state.error = None;
            });
            let (current_selection, _) = host.settings_theme(cx);
            if current_selection == ThemeSelection::Custom(id) {
                host.set_settings_theme(ThemeSelection::BuiltIn(base), false, window, cx);
                host.apply_appearance(window, cx);
                host.save_preferences(window, cx);
            }
            host.with_state_mut(cx, &mut |state, _| {
                // The focus the alert restored goes with the deleted row.
                state.focus_after_delete = Some(DeleteFocus {
                    restored: previous.clone(),
                });
            });
        }
        (Err(error), SaveOutcome::Deleted { .. }) => {
            host.with_state_mut(cx, &mut |state, _| {
                state.error = Some(format!("Could not delete the theme: {error:#}"));
            });
        }
    }
    host.notify_settings_page(cx);
}

/// Your themes card: the saved custom themes with Edit…, Export… and Delete…,
/// and New theme… and Import… for the card itself.
#[derive(IntoElement)]
pub struct YourThemesCard {
    host: Rc<dyn ThemeEditorHost>,
}

impl YourThemesCard {
    pub fn new(host: Rc<dyn ThemeEditorHost>) -> Self {
        Self { host }
    }
}

impl RenderOnce for YourThemesCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let host = self.host;
        let p = palette(cx);
        let custom_themes = host.custom_themes(cx);
        let full = custom_themes.len() >= MAX_CUSTOM_THEMES;
        let focus_ring = host.focus_ring(cx);
        let new_theme = host.page_focus("custom-themes-new", cx);
        let import_theme = host.page_focus("custom-themes-import", cx);
        let mut pending = false;
        let mut card_focus: Option<FocusHandle> = None;
        let mut notice: Option<String> = None;
        let mut error: Option<String> = None;
        host.with_state(cx, &mut |state, app_cx| {
            pending = state.save_pending() || state.transfer_pending();
            card_focus = Some(state.card_focus(app_cx));
            notice = state.notice().map(str::to_owned);
            error = state.error().map(str::to_owned);
        });
        let card_focus = card_focus.unwrap_or_else(|| cx.focus_handle());

        // New theme… is named by its visible label, which the kit's button
        // exposes when no other name is given; Import… says what it opens.
        let (new_label, import_name) = ("New theme…", "Import a theme file");
        // At the bound both actions are disabled, so their tooltips are the
        // only place that says what to do, in the words the bound's own
        // refusals use (`open_theme_editor`, `add_imported_theme`).
        let (new_tooltip, import_tooltip): (SharedString, SharedString) = if full {
            let bound = format!("Up to {MAX_CUSTOM_THEMES} custom themes can be saved.");
            (
                format!("{bound} Delete one before adding another.").into(),
                format!("{bound} Delete one before importing another.").into(),
            )
        } else {
            (
                "Create a theme from a built-in base".into(),
                "Add a theme from an exported JSON file".into(),
            )
        };
        #[cfg(any(test, feature = "test-support"))]
        {
            let recorded_names = vec![
                ("custom-themes-new".to_owned(), new_label.to_owned()),
                ("custom-themes-import".to_owned(), import_name.to_owned()),
            ];
            let recorded_tooltips = [
                ("custom-themes-new".to_owned(), new_tooltip.to_string()),
                (
                    "custom-themes-import".to_owned(),
                    import_tooltip.to_string(),
                ),
            ];
            host.with_state(cx, &mut |state, _| {
                *state.action_names.borrow_mut() = recorded_names.clone();
                *state.action_tooltips.borrow_mut() = recorded_tooltips.clone();
            });
            host.record_theme_header_actions(&recorded_names, &recorded_tooltips, cx);
        }

        let new_host = Rc::clone(&host);
        let import_host = Rc::clone(&host);
        let keep_host = Rc::clone(&host);
        let header_handles = vec![Some(new_theme.clone()), Some(import_theme.clone())];

        div()
            .id("custom-themes-card")
            .debug_selector(|| "custom-themes-card".into())
            // Not a tab stop; lets focus return to New theme… after a delete
            // removes the focused row (`State::card_focus`).
            .track_focus(&card_focus)
            .p_4()
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.subtle))
            .flex()
            .flex_col()
            .gap_3()
            // Centred on the title's first line, as every Settings row's
            // trailing control, inside the card's padding; too narrow for
            // them beside the text, the actions take a line of their own
            // below it, as the text sizes' controls do, New theme…'s "+" on
            // the title's edge, its transparent frame its label inset before
            // it.
            .child(
                wrapping_row(
                    div().debug_selector(|| "custom-themes-header".into()),
                    setting_description(
                        "Your themes",
                        "Start from any built-in theme, adjust its colors with a live preview, and save it under your own name.",
                        cx,
                    ),
                    div()
                        .debug_selector(|| "custom-themes-actions".into())
                        .on_children_prepainted(move |bounds, window, cx| {
                            keep_host.keep_in_view_bounds(
                                header_handles.clone(),
                                bounds,
                                window,
                                cx,
                            );
                        })
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_2()
                        .child(
                            button("custom-themes-new", new_label, "plus", false)
                                .track_focus(&new_theme)
                                // Every button on the card rings for keyboard
                                // focus only, from the shared ring: a key
                                // shows it, a pointer press ends it, so the
                                // theme editor's close by a pointer press
                                // leaves New theme… focused without a ring,
                                // and a key close draws it (decided
                                // 2026-11-10).
                                .focus_ring(focus_ring.shows(&new_theme))
                                .debug_selector(|| "custom-themes-new".into())
                                .disabled(pending || full)
                                .tooltip(new_tooltip)
                                .on_click(move |_, window, cx| {
                                    open_theme_editor(&new_host, None, window, cx);
                                }),
                        )
                        .child(
                            button("custom-themes-import", "Import…", "", false)
                                .track_focus(&import_theme)
                                .focus_ring(focus_ring.shows(&import_theme))
                                .debug_selector(|| "custom-themes-import".into())
                                .accessibility_label(import_name)
                                .disabled(pending || full)
                                .tooltip(import_tooltip)
                                .on_click(move |_, window, cx| {
                                    import_custom_theme(&import_host, window, cx);
                                }),
                        ),
                    // The `button` helper's height.
                    appearance::ui_size(28.),
                    settings_widgets::rem(),
                    cx,
                )
                // New theme…'s frame pads its icon by the helper's label
                // inset.
                .ghost_lead(appearance::ui_size(LABEL_INSET)),
            )
            .when(custom_themes.is_empty(), |card| {
                card.child(
                    div()
                        .debug_selector(|| "custom-themes-empty".into())
                        .text_size(appearance::ui_text(11.))
                        .text_color(rgb(p.muted))
                        .child("No custom themes yet."),
                )
            })
            .when(!custom_themes.is_empty(), |card| {
                card.child(render_custom_theme_rows(&host, &custom_themes, window, cx))
            })
            // The message quotes a path the user chose and, on a refusal, text
            // from the document. Both are clamped where they are built; this
            // second bound keeps the card's own height stable so the settings
            // below it never move, whatever a message turns out to say. The
            // source clamps count characters, not pixels, so a run of wide
            // glyphs or an unbreakable quoted token that wraps whole can still
            // overrun the second line: the ellipsis marks that cut at the
            // render site, and text that fits its two lines is left untouched.
            // Only a single-paragraph message gets that mark, and every import
            // and export notice and every document refusal is one: GPUI's
            // line-clamp truncation cuts a multi-paragraph text at the
            // paragraph break on its last allowed line. The folder picker's
            // failure is two lines, its guidance and then the service's error,
            // shortened where it is built (`folder_picker::failure`), so a cut
            // there drops the quoted error, not the guidance.
            .children(notice.map(|notice| {
                native_accessibility::static_text(
                    div()
                        .id("custom-themes-notice")
                        .debug_selector(|| "custom-themes-notice".into()),
                    notice.clone(),
                )
                .text_size(appearance::ui_text(12.))
                .text_color(rgb(p.muted))
                .line_clamp(2)
                .when(!notice.contains('\n'), |el| el.text_ellipsis())
                .child(notice)
            }))
            .children(error.map(|error| {
                // One text, so the bound and the accessible name cover the
                // whole message; a dialog failure's quoted service error is
                // muted (`styled_message`). The selector names the colors and
                // where the muted run starts, for tests.
                let detail = detail_start(&error);
                native_accessibility::static_text(
                    div()
                        .id("custom-themes-error")
                        .debug_selector(move || match detail {
                            Some(start) => format!(
                                "custom-themes-error-{:06x}-{start}-{:06x}",
                                p.warning, p.muted
                            ),
                            None => format!("custom-themes-error-{:06x}", p.warning),
                        }),
                    error.clone(),
                )
                .text_size(appearance::ui_text(12.))
                .text_color(rgb(p.warning))
                .line_clamp(2)
                .when(!error.contains('\n'), |el| el.text_ellipsis())
                .child(styled_message(&error, p.muted))
            }))
    }
}

/// The rows, `min(rows, 8)` × 30 px tall and virtualized with
/// `uniform_list` as the repository's other lists, so a Settings frame
/// lays out the rows on screen and not every saved theme. Past eight rows
/// the list scrolls inside the card with the toolkit scrollbar in a
/// reserved track; every row's Edit…, Export… and Delete… stay tab stops
/// in order (`State::row_focus`, `tab_theme_rows`)
/// and the row holding focus is scrolled into view (`reveal_focused_row`).
fn render_custom_theme_rows(
    host: &Rc<dyn ThemeEditorHost>,
    custom_themes: &[CustomTheme],
    window: &Window,
    cx: &App,
) -> AnyElement {
    const VISIBLE_ROWS: usize = 8;
    // The room the installed ring takes outside a focused row action,
    // which the list keeps above its first row and below its last, the
    // page reveal keeps around the revealed row, and the strips cover.
    let ring_room = appearance::button_ring_room(cx);
    let rows = custom_themes.len();
    let scrolls = rows > VISIBLE_ROWS;
    let row_height = appearance::ui_size(30.);
    let viewport = appearance::ui_size(30. * VISIBLE_ROWS as f32);

    let mut scrolled_out: Option<FocusHandle> = None;
    let mut revealed: Option<usize> = None;
    let mut scroll: Option<UniformListScrollHandle> = None;
    let mut page: Option<ScrollHandle> = None;
    let mut anchor_cell: Option<std::rc::Rc<std::cell::Cell<Option<Pixels>>>> = None;
    let mut anchor_value: Option<Pixels> = None;

    host.with_state(cx, &mut |state, app_cx| {
        state.retain_row_focus(custom_themes);
        let focused = state.focused_row(custom_themes, window, app_cx);
        scrolled_out = focused
            .as_ref()
            .filter(|focused| state.focus_scrolled_out(custom_themes, focused, window, app_cx))
            .map(|(_, handle)| handle.clone());
        revealed = state.reveal_focused_row(focused);
        scroll = Some(state.rows_scroll().clone());
        page = Some(state.page_scroll().clone());
        anchor_cell = Some(state.rows_anchor().clone());
        anchor_value = state.rows_anchor().get();
    });

    let scroll = scroll.unwrap_or_default();
    let page = page.unwrap_or_default();
    let anchor = anchor_cell.unwrap_or_default();

    // The Settings page scrolls too, and its viewport clips the ring of a
    // row the list has revealed as surely as the list would: the row
    // holding focus is revealed in the page as well, once per focus
    // change as in the list, with the installed ring's footprint of room
    // above and below it. It is placed where the list will stand once
    // its own reveal lands (`planned_rows_top`, as `rows_off_boundary`
    // judges the strips), from where the page last laid the rows out.
    if let Some(row) = revealed
        && let Some(anchor_y) = anchor_value
    {
        let top = anchor_y + page.offset().y + row_height * row as f32
            - planned_rows_top(&scroll, row_height, viewport, rows);
        reveal_in_page(&page, top - ring_room, top + row_height + ring_room);
    }

    // The list clips at its own bounds, the ring's room included, so a
    // row partly scrolled out of the viewport paints into that room. Two
    // strips of the card's surface cover the room while the rows stand
    // off a row boundary; on a boundary the rows fill the viewport
    // exactly and the room is the ring's alone (`rows_off_boundary`).
    let strips = scrolls && rows_off_boundary(&scroll, row_height, viewport, rows, window);
    let p = palette(cx);
    let surface = rgb(p.subtle);
    // Every row's fill, the import highlight and the hover surface, is
    // painted beneath all the rows rather than as the row's own
    // background: a row paints after the row above it, so its own fill
    // covered the bottom edge of the ring around a focused action on the
    // row above (`render_custom_theme_row` records where each row is
    // drawn, at most the nine rows the viewport can show).
    let drawn = std::rc::Rc::new(std::cell::RefCell::new(
        Vec::<settings_widgets::RowFill>::new(),
    ));
    let fills = drawn.clone();
    let list_scroll = scroll.clone();
    let wheel_scroll = scroll.clone();
    let scrollbar_scroll = scroll;
    let list_host = Rc::clone(host);
    let list_drawn = drawn;

    // The box the rows occupy in the card's column: exactly the rows, so
    // the card, the row pitch and everything below the card stay where
    // the plain stack put them. The list itself is positioned over it the
    // ring's room taller at each end (`ring_room`) rather than laid out with
    // negative margins: an absolute child does not enter taffy's sizing
    // of the card, whereas a flow child whose margins pull its content
    // contribution below its flex basis collapses the card's content
    // height under max-content sizing (taffy 0.13 scales that negative
    // difference by the item's inner flex basis).
    div()
        .debug_selector(|| "custom-themes-rows-box".into())
        .relative()
        // The rows' hover surface bleeds into the card padding so the row
        // content aligns with the card title.
        .mx(appearance::ui_size(-8.))
        .h(appearance::ui_size(30. * rows.min(VISIBLE_ROWS) as f32))
        .flex_shrink_0()
        // The first row starts the ring's room below the list's top; the
        // page's offset, applied to these bounds, is taken back out.
        .on_children_prepainted(move |children, _, _| {
            if let Some(list) = children.first() {
                anchor.set(Some(list.top() + ring_room - page.offset().y));
            }
        })
        .child(
            div()
                .debug_selector(|| "custom-themes-rows".into())
                // The kit's focus ring sits outside a row action and the
                // list clips to its own bounds, so the list keeps the
                // ring's room above its first row and below its last,
                // over the card's gaps: the rows and the card do not move
                // (`DESIGN.md`).
                .absolute()
                .top(-ring_room)
                .bottom(-ring_room)
                .left_0()
                .right_0()
                .when_some(scrolled_out, |list, handle| list.track_focus(&handle))
                // The list sits inside the Settings page's own scroll
                // container, and GPUI's scroll listeners never stop a
                // wheel event, so a step over the rows would move the
                // list and the page together. Nested scrolling chains
                // natively: the step is the list's while the list can
                // still move that way, and the page's only once it
                // cannot. The list's listener has already added the step
                // when this one runs (bubble order, innermost first), so
                // the offset it left, less the step, is where the list
                // stood.
                .on_scroll(move |event, window, cx| {
                    let state = wheel_scroll.0.borrow();
                    let Some(size) = state.last_item_size else {
                        return;
                    };
                    let step = event.delta.pixel_delta(window.line_height()).y;
                    if step.is_zero() {
                        return;
                    }
                    let reach = (size.contents.height - size.item.height).max(Pixels::ZERO);
                    let before = state.base_handle.offset().y - step;
                    let list_moves = if step < Pixels::ZERO {
                        before > px(0.5) - reach
                    } else {
                        before < px(-0.5)
                    };
                    if list_moves {
                        cx.stop_propagation();
                    }
                })
                .child(
                    canvas(
                        |_, _, _| (),
                        move |_, (), window, cx| {
                            for row in fills.take() {
                                // What the row's own background and hover
                                // style painted: the plain hover surface
                                // under the pointer, and on the imported
                                // row the selected surface, blended as a
                                // hovered selected row under the pointer.
                                let hover = row_hovered(&row.hitbox, window, cx);
                                let color = match (row.imported, hover) {
                                    (imported, true) => p.row_hover(imported),
                                    (true, false) => p.selected,
                                    (false, false) => continue,
                                };
                                let color = Hsla::from(rgb(color));
                                window.with_content_mask(Some(row.mask), |window| {
                                    window.paint_quad(quad(
                                        row.bounds,
                                        Corners::all(ROW_RADIUS)
                                            .clamp_radii_for_quad_size(row.bounds.size),
                                        color,
                                        Edges::default(),
                                        color.alpha(0.),
                                        BorderStyle::default(),
                                    ))
                                });
                            }
                        },
                    )
                    .absolute()
                    .size_full(),
                )
                .child(native_accessibility::clips_children(
                    uniform_list(
                        "custom-theme-rows",
                        rows,
                        move |range: std::ops::Range<usize>, window, cx| {
                            let themes = list_host.custom_themes(cx);
                            let mut next_focus: Option<(FocusHandle, RowFocus)> = None;
                            let mut warnings: Vec<usize> = Vec::new();
                            let mut pending = false;
                            let mut imported: Option<u32> = None;
                            let mut handles: Vec<(usize, FocusHandle, [FocusHandle; 3])> =
                                Vec::with_capacity(range.len());

                            list_host.with_state(cx, &mut |state, app_cx| {
                                // Tab across the viewport boundary asked for a
                                // row this render draws: its actions are tab
                                // stops from this frame on, so the next frame
                                // focuses one or takes the key's step.
                                if let Some((row, action)) =
                                    state.take_row_focus_request(&range, themes.len())
                                {
                                    let handle = state.row_focus(themes[row].id, app_cx);
                                    next_focus = Some((handle, action));
                                }
                                warnings = state.warning_counts(&themes);
                                pending = state.save_pending() || state.transfer_pending();
                                imported = state.imported();
                                for index in range.clone() {
                                    if let Some(theme) = themes.get(index) {
                                        let (row_handle, action_handles) =
                                            state.row_handles(theme.id, app_cx);
                                        handles.push((index, row_handle, action_handles));
                                    }
                                }
                            });

                            if let Some((handle, action)) = next_focus {
                                window.on_next_frame(move |window, cx| {
                                    State::focus_row_action(&handle, action, window, cx);
                                });
                            }

                            let (theme_sel, follow_system) = list_host.settings_theme(cx);
                            let active =
                                (!follow_system).then(|| theme_sel.resolve(&themes).selection);
                            let focus_ring = list_host.focus_ring(cx);

                            handles
                                .into_iter()
                                .filter_map(|(index, row_handle, action_handles)| {
                                    let count = warnings.get(index).copied().unwrap_or(0);
                                    render_custom_theme_row(
                                        &list_host,
                                        &themes,
                                        index,
                                        count,
                                        pending,
                                        imported,
                                        active,
                                        &focus_ring,
                                        row_handle,
                                        action_handles,
                                        &list_drawn,
                                        cx,
                                    )
                                })
                                .collect::<Vec<_>>()
                        },
                    )
                    .size_full()
                    // The ring's room: the list's content mask is its own
                    // bounds, padding included, while the rows are laid
                    // out inside it.
                    .py(ring_room)
                    // The scrollbar paints an absolute overlay; reserve
                    // its track so the thumb never covers Delete….
                    .when(scrolls, |list| list.pr(Scrollbar::width()))
                    .track_scroll(&list_scroll),
                )),
        )
        .when(strips, |list| {
            // Painted after the rows, over the ring's room at each end
            // of the viewport and nothing of the rows' box; absolute, so
            // the card and the rows keep their geometry.
            let strip = |name: &'static str| {
                div()
                    .debug_selector(move || name.into())
                    .absolute()
                    .left_0()
                    .right_0()
                    .h(ring_room)
                    .bg(surface)
            };
            list.child(strip("custom-themes-ring-room-top").top(-ring_room))
                .child(strip("custom-themes-ring-room-bottom").bottom(-ring_room))
        })
        .when(scrolls, |list| {
            list.child(
                div()
                    .debug_selector(|| "custom-themes-scrollbar".into())
                    .absolute()
                    // The track is the rows' box, not the ring's room.
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(Scrollbar::width())
                    .child(
                        Scrollbar::vertical(&scrollbar_scroll)
                            .id("custom-themes-scrollbar")
                            .mode(ScrollbarMode::Always)
                            // The handle's bounds include the ring's
                            // room; the thumb is sized from the rows'
                            // viewport and their content, as before it.
                            .viewport_from_layout()
                            .scroll_size(size(
                                Pixels::ZERO,
                                appearance::ui_size(30. * rows as f32),
                            )),
                    ),
            )
        })
        .into_any_element()
}

/// One Your themes row, built only while it is in the list's viewport.
/// The row records where it is drawn in `drawn`, and the list paints its
/// fill beneath the rows (`render_custom_theme_rows`).
#[expect(clippy::too_many_arguments)]
fn render_custom_theme_row(
    host: &Rc<dyn ThemeEditorHost>,
    custom_themes: &[CustomTheme],
    index: usize,
    warnings: usize,
    pending: bool,
    imported: Option<u32>,
    active: Option<ThemeSelection>,
    focus_ring: &focus_ring::FocusRing,
    row_focus_handle: FocusHandle,
    [edit, export, delete]: [FocusHandle; 3],
    drawn: &std::rc::Rc<std::cell::RefCell<Vec<settings_widgets::RowFill>>>,
    cx: &App,
) -> Option<AnyElement> {
    let theme = custom_themes.get(index)?;
    let p = palette(cx);
    let id = theme.id;
    let t = theme.palette;
    let is_active = active == Some(ThemeSelection::Custom(id));
    let [edit_name, export_name, delete_name] =
        ["Edit", "Export", "Delete"].map(|action| format!("{action} {} theme", theme.name));
    #[cfg(any(test, feature = "test-support"))]
    {
        let recorded = [
            (format!("edit-custom-theme-{id}"), edit_name.clone()),
            (format!("export-custom-theme-{id}"), export_name.clone()),
            (format!("delete-custom-theme-{id}"), delete_name.clone()),
        ];
        host.with_state(cx, &mut |state, _| {
            state
                .action_names
                .borrow_mut()
                .extend(recorded.iter().cloned());
        });
        host.extend_theme_row_action_names(&recorded, cx);
    }

    let edit_host = Rc::clone(host);
    let export_host = Rc::clone(host);
    let delete_host = Rc::clone(host);

    let row = div()
        .id(("custom-theme", id as usize))
        .debug_selector(move || format!("custom-theme-{id}"))
        // Not a tab stop; lets a render find the row holding focus and
        // lets Tab reach the row's actions once it is drawn
        // (`State::row_focus`).
        .track_focus(&row_focus_handle)
        .w_full()
        .h(appearance::ui_size(30.))
        .px(appearance::ui_size(8.))
        .rounded(ROW_RADIUS)
        // A hovered row takes the hover surface. A just-imported theme
        // is highlighted on the selected surface. It is added, not
        // applied: the checkmark still marks the theme the window
        // uses. Hovering the row is not a card action, so it keeps
        // the highlight, blended as a hovered selected row, rather
        // than replacing it with the plain hover surface. The list
        // paints every one of these fills beneath all the rows from
        // what this probe records, so no row paints a fill of its own
        // over the ring of a focused action on the row above. The
        // empty hover style still has GPUI draw the page again when
        // the pointer enters or leaves the row.
        .child({
            let drawn = drawn.clone();
            let imported = imported == Some(id);
            canvas(
                move |bounds, window, _| {
                    drawn.borrow_mut().push(settings_widgets::RowFill {
                        bounds,
                        mask: window.content_mask(),
                        hitbox: window.insert_hitbox(bounds, HitboxBehavior::Normal),
                        imported,
                    })
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        })
        .hover(|row| row)
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .rounded(px(3.))
                .overflow_hidden()
                .border_1()
                .border_color(rgb(p.border))
                .child(swatch_run(
                    [t.canvas, t.panel, t.accent, t.added, t.removed],
                    appearance::ui_size(8.),
                    appearance::ui_size(16.),
                    Pixels::ZERO,
                    Pixels::ZERO,
                )),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(appearance::ui_text(12.))
                .text_color(rgb(p.text))
                .child(theme.name.clone()),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_size(appearance::ui_text(11.))
                .text_color(rgb(p.muted))
                .child(theme.base.label()),
        )
        .when(is_active, |row| row.child(icon("check", 12., p.accent)))
        .child(div().flex_1())
        .when(warnings > 0, |row| {
            let text =
                gitturtle_ui::counted(warnings, "readability warning", "readability warnings");
            row.child(
                native_accessibility::static_text(
                    div().id(("custom-theme-warnings", id as usize)),
                    format!("{}: {text}", theme.name),
                )
                .flex()
                .items_center()
                .gap_1()
                .text_size(appearance::ui_text(11.))
                .text_color(rgb(p.muted))
                .child(warning_glyph(p))
                .child(warnings.to_string()),
            )
        })
        .child(
            button(("edit-custom-theme", id as usize), "Edit…", "", false)
                .track_focus(&edit)
                // Ringed for keyboard focus only, as every button on the
                // card is (decided 2026-11-10).
                .focus_ring(focus_ring.shows(&edit))
                .debug_selector(move || format!("edit-custom-theme-{id}"))
                .accessibility_label(edit_name)
                .disabled(pending)
                .on_click(move |_, window, cx| {
                    open_theme_editor(&edit_host, Some(id), window, cx);
                }),
        )
        .child(
            // The kit's own button tooltip carries the only
            // statement of what Export… writes, and it never
            // opened here: the same declaration opens on the
            // card header, and the row's hover style is the one
            // structural difference. GPUI's element tooltip is
            // driven from prepaint and absolute bounds instead of
            // the kit's hover listener, so it opens inside the
            // row. The holder is a shrink-wrapped flex box around
            // the button and takes no space of its own.
            div()
                .id(("export-custom-theme-hover", id as usize))
                .flex()
                .flex_shrink_0()
                .tooltip(|window, cx| {
                    Tooltip::element(|_, _| {
                        div()
                            .id("export-custom-theme-tooltip")
                            .debug_selector(|| "export-custom-theme-tooltip".into())
                            .child("Save this theme as a JSON file")
                    })
                    .build(window, cx)
                })
                .child(
                    button(("export-custom-theme", id as usize), "Export…", "", false)
                        .track_focus(&export)
                        .focus_ring(focus_ring.shows(&export))
                        .debug_selector(move || format!("export-custom-theme-{id}"))
                        .accessibility_label(export_name)
                        .disabled(pending)
                        .on_click(move |_, window, cx| {
                            export_custom_theme(&export_host, id, window, cx);
                        }),
                ),
        )
        .child(
            button(("delete-custom-theme", id as usize), "Delete…", "", false)
                .track_focus(&delete)
                .focus_ring(focus_ring.shows(&delete))
                .debug_selector(move || format!("delete-custom-theme-{id}"))
                .accessibility_label(delete_name)
                .disabled(pending)
                .on_click(move |_, window, cx| {
                    confirm_delete_theme(&delete_host, id, window, cx);
                }),
        );
    Some(row.into_any_element())
}

pub struct TokenRow {
    pub kind: TokenKind,
    pub hex: Entity<InputState>,
    pub picker: Entity<ColorPickerState>,
    /// The field holds text that is not `#rrggbb`; the draft keeps the last valid value.
    pub invalid: bool,
    /// The row as its own view, so a dialog frame rebuilds only the rows it
    /// alters ([`TokenRowView`]).
    pub view: Entity<TokenRowView>,
}

/// What a token row shows from its form: [`ThemeForm::render`] builds a row
/// again exactly when this differs from what the row last showed.
#[derive(Clone, Copy, PartialEq)]
struct RowKey {
    color: u32,
    invalid: bool,
    flagged: bool,
    pending: bool,
    /// The applied palette: the row's text, borders and rings follow it.
    active: Palette,
    rem: Pixels,
    /// The trigger draws its keyboard ring ([`ThemeForm::focus_ring`]).
    picker_ringed: bool,
}

/// One token row of the editor, a view the form embeds with
/// [`Entity::cached`], so a frame that alters one row, a keystroke or a caret
/// blink in its hex field, replays the other rows instead of building them.
///
/// The form owns the row and its state ([`TokenRow`]); the row renders
/// `ThemeForm::render_row` through a weak handle and keeps no state of its
/// own. It is built again in three ways:
/// - the form's render compares each row's [`RowKey`] with the last one the
///   row showed and embeds a changed row uncached for that frame, so every
///   form-side change (draft color, validity, readability flag, a pending
///   save, a palette application, the text size, the picker trigger's
///   keyboard ring) builds it without a notify site;
/// - the row observes its hex field and its color picker: the field's view
///   node is registered outside the row (`settings_widgets::ViewNodeAnchor`, as
///   the Settings page does), so the kit input's notify from paint on every
///   frame dirties the field and the form but not the row, and the typing,
///   caret, selection and popover changes the row must show reach it through
///   these observers;
/// - GPUI's own refresh (hover, press, focus, a window refresh) builds every
///   cached view, and a frame that moves or resizes a row (a scroll, a
///   resize, the dialog's opening slide) builds it for its new bounds.
pub struct TokenRowView {
    form: WeakEntity<ThemeForm>,
    kind: TokenKind,
    /// The key the last build showed.
    seen: Option<RowKey>,
    /// Test-only: builds of this row.
    #[cfg(any(test, feature = "test-support"))]
    pub renders: usize,
    _subscriptions: [Subscription; 2],
}

impl TokenRowView {
    fn new(
        form: WeakEntity<ThemeForm>,
        kind: TokenKind,
        hex: &Entity<InputState>,
        picker: &Entity<ColorPickerState>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            form,
            kind,
            seen: None,
            #[cfg(any(test, feature = "test-support"))]
            renders: 0,
            _subscriptions: [
                cx.observe(hex, |_, _, cx| cx.notify()),
                cx.observe(picker, |_, _, cx| cx.notify()),
            ],
        }
    }
}

impl Render for TokenRowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.renders += 1;
        }
        let Some(form) = self.form.upgrade() else {
            return div().into_any_element();
        };
        let form = form.read(cx);
        let row = form.row(self.kind);
        let key = form.row_key(row, window, cx);
        self.seen = Some(key);
        form.render_row(row, key.flagged, key.active, window, cx)
    }
}

pub struct ThemeForm {
    owner: Rc<dyn ThemeEditorHost>,
    pub editing: Option<u32>,
    /// The saved themes when the editor opened, for inline name checks. Save
    /// checks again against the window's current list.
    pub customs: Vec<CustomTheme>,
    pub name: Entity<InputState>,
    pub name_error: Option<String>,
    pub base: ThemeChoice,
    /// A base chosen after edits, waiting for Replace colors or Keep colors.
    pub pending_base: Option<ThemeChoice>,
    pub draft: Palette,
    /// The draft's miniature, kept beside the draft so a frame that changes
    /// only the name, the warnings or the focus reuses it
    /// (`settings_widgets::ThemePreviewBody`).
    pub preview_body: Entity<settings_widgets::ThemePreviewBody>,
    /// Test-only: when this form last painted, so a test can place the
    /// edit-frame probe's paint after the dialog layer's.
    #[cfg(any(test, feature = "test-support"))]
    pub painted: Option<Instant>,
    /// Test-only: builds of this form, so a test can assert that a keystroke
    /// in the dialog rebuilds the dialog and reuses the Settings page behind it.
    #[cfg(any(test, feature = "test-support"))]
    pub renders: usize,
    pub rows: Vec<TokenRow>,
    pub warnings: Vec<ReadabilityIssue>,
    pub pending: bool,
    pub visible: bool,
    pub error: Option<String>,
    /// The token column (wide layout) or the whole body (stacked): group
    /// labels and rows are its direct children. Each row reports its hex
    /// field and its picker's trigger (`column_row`), and the stacked body
    /// the Readability list after them (`report_warnings`), so the control
    /// holding focus scrolls into view, with its ring's room, in the frame
    /// that first draws the focus, a pointer's focus included, and again in
    /// the frame after a resize or text-size change that cuts it, as the
    /// project hub's form does (decided 2026-11-10): revealed only on a
    /// focus change, a trigger Tab had shown low in the column was left cut
    /// by a window shrunk under it.
    pub column: FocusReveal,
    /// The wide layout's preview-and-warnings column, which keeps the
    /// Readability list in view as `column` keeps a row's controls
    /// (`report_warnings`). The stacked body ends its frames too, with
    /// nothing drawn in it, so a widening finds the focus the last frame
    /// drew and reveals the list only where the stacked body showed it
    /// (`hand_over_warnings`): recorded only while wide, it counted the
    /// list's focus as new once widened and revealed a list the person had
    /// scrolled out of the stacked body's view.
    pub side: FocusReveal,
    /// The last render used the two-column layout.
    pub wide: bool,
    /// Wrap the toolkit buttons, whose own focus handles are private. Return
    /// arrives as the dialog's Confirm action before any key listener runs, so
    /// `confirm_pressed` activates the wrapped button that contains focus.
    pub keep_focus: FocusHandle,
    pub replace_focus: FocusHandle,
    pub reset_focus: FocusHandle,
    pub cancel_focus: FocusHandle,
    pub save_focus: FocusHandle,
    /// The window's keyboard ring: a picker's trigger draws its ring only
    /// while it holds focus a key gave it, so a picker opened and closed by
    /// the pointer leaves its trigger focused without one, and Escape, Enter
    /// or Space closing a picker shows it.
    focus_ring: focus_ring::FocusRing,
    /// The Readability list is a tab stop, so the keyboard can bring it into view.
    pub warnings_focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl ThemeForm {
    #[expect(clippy::too_many_arguments)]
    pub fn new(
        owner: Rc<dyn ThemeEditorHost>,
        editing: Option<u32>,
        name: String,
        base: ThemeChoice,
        palette: Palette,
        customs: Vec<CustomTheme>,
        focus_ring: focus_ring::FocusRing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name_error = custom::validate_theme_name(&name, &customs, editing).err();
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(name)
                .placeholder("Theme name")
        });
        // Return reaches the form as the dialog's Confirm action (see
        // `confirm_pressed`), so no field subscribes to PressEnter.
        let mut subscriptions =
            vec![
                cx.subscribe_in(&name, window, |this, _, event: &InputEvent, _, cx| {
                    if let InputEvent::Change = event {
                        let name = this.name.read(cx).value().to_string();
                        this.name_error =
                            custom::validate_theme_name(&name, &this.customs, this.editing).err();
                        cx.notify();
                    }
                }),
            ];
        let warnings_focus = cx.focus_handle().tab_stop(true);
        let form = cx.entity().downgrade();
        let mut rows = Vec::with_capacity(TokenKind::ALL.len());
        for kind in TokenKind::ALL {
            let color = palette.get(kind);
            let hex = cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(custom::format_hex(color))
                    .placeholder("#rrggbb")
            });
            let picker =
                cx.new(|cx| ColorPickerState::new(window, cx).default_value(rgb_hsla(color)));
            subscriptions.push(cx.subscribe_in(
                &hex,
                window,
                move |this, _, event: &InputEvent, window, cx| {
                    if let InputEvent::Change = event {
                        this.hex_changed(kind, window, cx);
                    }
                },
            ));
            subscriptions.push(cx.subscribe_in(
                &picker,
                window,
                move |this, _, event: &ColorPickerEvent, window, cx| {
                    if let ColorPickerEvent::Change(Some(color)) = event {
                        this.picker_changed(kind, *color, window, cx);
                    }
                },
            ));
            let view = cx.new(|cx| TokenRowView::new(form.clone(), kind, &hex, &picker, cx));
            rows.push(TokenRow {
                kind,
                hex,
                picker,
                invalid: false,
                view,
            });
        }
        Self {
            owner,
            editing,
            customs,
            name,
            name_error,
            base,
            pending_base: None,
            draft: palette,
            preview_body: cx.new(|_| settings_widgets::ThemePreviewBody::new(palette)),
            #[cfg(any(test, feature = "test-support"))]
            painted: None,
            #[cfg(any(test, feature = "test-support"))]
            renders: 0,
            rows,
            warnings: palette.readability_issues(),
            pending: false,
            visible: true,
            error: None,
            column: FocusReveal::new(Trigger::AnyFocus),
            side: FocusReveal::new(Trigger::AnyFocus),
            wide: false,
            keep_focus: cx.focus_handle(),
            replace_focus: cx.focus_handle(),
            reset_focus: cx.focus_handle(),
            cancel_focus: cx.focus_handle(),
            save_focus: cx.focus_handle(),
            focus_ring,
            warnings_focus,
            _subscriptions: subscriptions,
        }
    }

    /// Group labels and token rows, in render order.
    pub const TOKEN_ENTRIES: usize = TokenGroup::ALL.len() + TokenKind::ALL.len();

    /// The Base button and its menu share this width.
    pub fn base_width() -> Pixels {
        appearance::ui_size(200.)
    }

    /// Seven monospace characters at the small input size, the caret and the
    /// toolkit's 10 px right margin (below which the field scrolls the leading
    /// `#` out of view), inside 8 px padding and a 1 px border on each side.
    pub fn hex_width() -> Pixels {
        appearance::ui_size(78.)
    }

    /// The narrowest hex field that never scrolls a seven-character value:
    /// the toolkit keeps the caret [`Self::HEX_CARET_MARGIN`] inside the text
    /// area, which the small input pads by 8 px and borders by 1 px per side.
    #[cfg(any(test, feature = "test-support"))]
    pub fn hex_fit_width(window: &Window) -> Pixels {
        let font = gpui_kit::Font {
            family: mono().into(),
            ..Default::default()
        };
        let size = window.rem_size() * 0.875;
        let text: SharedString = "#ffffff".into();
        let run = TextRun {
            len: text.len(),
            font,
            color: gpui_kit::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window.text_system().shape_line(text, size, &[run], None);
        line.width() + Self::HEX_CARET_MARGIN + px(2. * 8.) + px(2. * 1.)
    }

    /// `RIGHT_MARGIN` of the toolkit's single-line input element.
    #[cfg(any(test, feature = "test-support"))]
    pub const HEX_CARET_MARGIN: Pixels = px(10.);

    /// The tallest the form may be: the window less its client-decoration
    /// frame, the status bar, the 16 px above the bar and the alert's fixed
    /// chrome, each term drawn at a whole device pixel as the window's layout
    /// snaps it.
    pub fn max_height(window: &Window, cx: &App) -> Pixels {
        Self::max_height_for(
            window.viewport_size().height,
            WindowFrame::of(window),
            window.rem_size(),
            appearance::ui_size(STATUS_BAR_HEIGHT),
            appearance::button_ring_room(cx),
            |length| window.pixel_snap(length),
        )
    }

    /// [`Self::max_height`] for a window `viewport` tall with `frame` around
    /// its content, whose layout snaps a length with `snap`, with the alert's
    /// text at `rem`, the status bar `status_bar` tall and a focused Button's
    /// ring `ring_room` outside its edge.
    ///
    /// The alert lays itself out inside the frame's paddings and opens a
    /// tenth of that height down; the window's content, and the status bar
    /// at its foot, ends inside the paddings and the frame's border. The
    /// panel's lower edge stays 16 px above the bar's top edge. Inside the
    /// panel are its 1 px border and 16 px padding above, the title's
    /// one-rem line with the kit's half-rem gap under it, the form, which
    /// holds the footer and the ring's room under its buttons, the alert's
    /// gap above its empty footer slot, which is the rest of the 16 px
    /// padding under the footer, and the 1 px border below. The rem terms
    /// and the bar follow the interface text size, and the pixel terms do
    /// not. GPUI draws each term at the nearest device pixel, halves toward
    /// zero, so each is counted that way (at scale 1 the 6.5 px gap at
    /// 13 pt is 6 px), and the cap, whole device pixels in turn, is drawn as
    /// computed. The body takes what the header, the base question and the
    /// footer leave, by layout.
    pub fn max_height_for(
        viewport: Pixels,
        frame: WindowFrame,
        rem: Pixels,
        status_bar: Pixels,
        ring_room: Pixels,
        snap: impl Fn(Pixels) -> Pixels,
    ) -> Pixels {
        let panel_top =
            frame.padding_top + snap((viewport - frame.padding_top - frame.padding_bottom) / 10.);
        let status_top = viewport - frame.padding_bottom - frame.border_bottom - snap(status_bar);
        let chrome = snap(px(1.))
            + snap(px(16.))
            + snap(rem)
            + snap(rem * 0.5)
            + snap(DIALOG_FOOTER_GAP - ring_room)
            + snap(px(1.));
        (status_top - snap(px(16.)) - panel_top - chrome).max(px(200.))
    }

    /// A token row's index among the scroll container's children, which are
    /// the group labels and rows interleaved in `TokenKind::ALL` order.
    #[cfg(any(test, feature = "test-support"))]
    pub fn row_entry(kind: TokenKind) -> usize {
        let mut index = 0;
        for group in TokenGroup::ALL {
            index += 1;
            for candidate in TokenKind::ALL.iter().filter(|k| k.group() == group) {
                if *candidate == kind {
                    return index;
                }
                index += 1;
            }
        }
        index
    }

    /// `warnings`, the Readability list, reported to `reveal`, the reveal of
    /// the container that holds it (`side` in the wide layout, `column`
    /// stacked), which shows it with the ring's room as it shows a row's
    /// controls: in the frame that first draws its focus, a pointer's
    /// included, and in the frame after a resize or text-size change that
    /// cuts it. Scrolled into view only as it gained focus, the list was
    /// left cut by a window shrunk under it. The wrapper is laid out as the
    /// list and takes no focus.
    fn report_warnings(&self, reveal: &FocusReveal, warnings: AnyElement, cx: &App) -> Div {
        div()
            .on_children_prepainted(reveal.control(
                self.warnings_focus.clone(),
                appearance::button_ring_room(cx),
            ))
            .child(warnings)
    }

    /// A layout that crosses the breakpoint moves the Readability list
    /// between the side column and the stacked body, two containers that
    /// each keep only what they drew: where the one it leaves showed it
    /// holding focus in the last frame, as that container's reveal judges it
    /// (`FocusReveal::shows_focus`), the one it enters reveals it, in the
    /// next frame, as a resize does within one, and otherwise leaves it
    /// where it lies. Narrowed from 1,440 × 900 to 1,000 × 680, the focused
    /// list moved below the stacked body's fold and stayed there; widened
    /// from a 1,000 × 420 stacked body scrolled to its top, a list out of
    /// view there was scrolled into the side column.
    fn hand_over_warnings(&self, wide: bool, window: &Window) {
        if wide == self.wide || !self.warnings_focus.is_focused(window) {
            return;
        }
        let (from, to) = if wide {
            (&self.column, &self.side)
        } else {
            (&self.side, &self.column)
        };
        if from.shows_focus() {
            to.reveal_next_focus();
        }
    }

    /// Return, delivered as the dialog's Confirm action and routed by focus:
    /// Name submits, a hex field commits its value, a wrapped button activates
    /// (the toolkit's own Enter click never runs once the action is handled),
    /// and anything else (Base, a picker, the Readability list) does nothing.
    ///
    /// Return acts only for an Enter whose press began on the control it acts
    /// on, as the rewrite review's list does: the dialog confirms each fresh
    /// key-down, and under X11 a held Enter's repeats arrive as fresh
    /// presses, so a repeat after focus moved onto Save, Cancel or Reset, as
    /// a picker closed by Enter in its hex field once gave focus to Save,
    /// saved the theme or closed the editor. Such a press acts on nothing
    /// until its key-up and a new key-down.
    ///
    /// It acts once for a held Enter where focus stays, too: a repeat, which
    /// X11 sends as a fresh press the dialog confirms, began on the control
    /// it lands on, so a held Return in Name began another save after each
    /// failed or refused one, each announcing its error again.
    fn confirm_pressed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(focused) = window.focused(cx) else {
            return;
        };
        if gpui_kit::base::enter_press_is_repeat(window, cx)
            || !gpui_kit::base::enter_press_began_on(&focused, window, cx)
        {
            return;
        }
        if focused == self.name.read(cx).focus_handle(cx) {
            self.submit(window, cx);
        } else if let Some(kind) = self
            .rows
            .iter()
            .find(|row| row.hex.read(cx).focus_handle(cx) == focused)
            .map(|row| row.kind)
        {
            self.hex_committed(kind, window, cx);
        } else if self.keep_focus.contains_focused(window, cx) {
            self.resolve_base(false, window, cx);
        } else if self.replace_focus.contains_focused(window, cx) {
            self.resolve_base(true, window, cx);
        } else if self.reset_focus.contains_focused(window, cx) {
            self.reset(window, cx);
        } else if self.cancel_focus.contains_focused(window, cx) {
            if self.cancel(window, cx) {
                window.close_dialog(cx);
            }
        } else if self.save_focus.contains_focused(window, cx) {
            self.submit(window, cx);
        }
    }

    pub fn row(&self, kind: TokenKind) -> &TokenRow {
        &self.rows[TokenKind::ALL
            .iter()
            .position(|candidate| *candidate == kind)
            .expect("every token has a row")]
    }

    fn row_mut(&mut self, kind: TokenKind) -> &mut TokenRow {
        let index = TokenKind::ALL
            .iter()
            .position(|candidate| *candidate == kind)
            .expect("every token has a row");
        &mut self.rows[index]
    }

    /// What `row` shows from this form in the current frame ([`RowKey`]).
    fn row_key(&self, row: &TokenRow, window: &Window, cx: &App) -> RowKey {
        RowKey {
            color: self.draft.get(row.kind),
            invalid: row.invalid,
            flagged: self
                .warnings
                .iter()
                .any(|issue| issue.tokens().any(|kind| kind == row.kind)),
            pending: self.pending,
            active: palette(cx),
            rem: window.rem_size(),
            picker_ringed: self.focus_ring.shows(&row.picker.focus_handle(cx)),
        }
    }

    /// `row` for the token column: its cached view when the row already shows
    /// the current frame's [`RowKey`], else built this frame. Assistive
    /// technology reads accessibility nodes only from prepainted elements, so
    /// while it is active every row is built, as the Settings page is.
    fn row_element(&self, row: &TokenRow, window: &Window, cx: &App) -> AnyElement {
        let key = self.row_key(row, window, cx);
        if !window.is_a11y_active() && row.view.read(cx).seen == Some(key) {
            row.view
                .clone()
                .cached(
                    StyleRefinement::default()
                        .w_full()
                        .h(appearance::ui_size(30.))
                        .flex_shrink_0(),
                )
                .into_any_element()
        } else {
            row.view.clone().into_any_element()
        }
    }

    /// `row` in the token column, reporting its hex field and its picker's
    /// trigger to the column's reveal (`column`): the wrapper is laid out as
    /// the row, whose cached view keeps its own prepaint, while the
    /// wrapper's report runs in every frame the form draws.
    fn column_row(&self, row: &TokenRow, window: &Window, cx: &App) -> AnyElement {
        let focus = vec![
            row.hex.read(cx).focus_handle(cx),
            row.picker.focus_handle(cx),
        ];
        div()
            .w_full()
            .h(appearance::ui_size(30.))
            .flex_shrink_0()
            .on_children_prepainted(self.column.group(focus, appearance::button_ring_room(cx)))
            .child(self.row_element(row, window, cx))
            .into_any_element()
    }

    fn can_save(&self) -> bool {
        !self.pending && self.name_error.is_none() && self.rows.iter().all(|row| !row.invalid)
    }

    /// Typing in a hex field: a valid value updates the draft; anything else
    /// marks the field and keeps the last valid draft.
    fn hex_changed(&mut self, kind: TokenKind, window: &mut Window, cx: &mut Context<Self>) {
        // `gitturtle.theme_edit_frame_ms` starts here, before the parse.
        let started = trace_stamp();
        let value = self.row(kind).hex.read(cx).value().to_string();
        match custom::parse_hex(value.trim()) {
            Some(color) => {
                self.row_mut(kind).invalid = false;
                if self.draft.get(kind) != color {
                    self.draft.set(kind, color);
                    self.sync_picker(kind, color, window, cx);
                    self.draft_changed(started, window, cx);
                }
            }
            None => self.row_mut(kind).invalid = true,
        }
        cx.notify();
    }

    /// Return in a hex field writes the value back in canonical `#rrggbb` form.
    fn hex_committed(&mut self, kind: TokenKind, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.row(kind).hex.read(cx).value().to_string();
        if let Some(color) = custom::parse_hex(value.trim()) {
            let text = custom::format_hex(color);
            if text != value {
                self.row(kind)
                    .hex
                    .clone()
                    .update(cx, |input, cx| input.set_value(text, window, cx));
            }
        }
    }

    fn picker_changed(
        &mut self,
        kind: TokenKind,
        color: Hsla,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let started = trace_stamp();
        let color = hsla_rgb(color);
        if self.draft.get(kind) == color && !self.row(kind).invalid {
            return;
        }
        self.draft.set(kind, color);
        self.row_mut(kind).invalid = false;
        let hex = self.row(kind).hex.clone();
        hex.update(cx, |input, cx| {
            input.set_value(custom::format_hex(color), window, cx)
        });
        self.draft_changed(started, window, cx);
        cx.notify();
    }

    fn sync_picker(&self, kind: TokenKind, color: u32, window: &mut Window, cx: &mut App) {
        let picker = self.row(kind).picker.clone();
        if picker.read(cx).value().map(hsla_rgb) != Some(color) {
            picker.update(cx, |picker, cx| {
                picker.set_value(rgb_hsla(color), window, cx)
            });
        }
    }

    /// Recompute the warnings and hand the draft to the window's coalesced
    /// preview; `started` is the edit's handler entry for the frame trace.
    fn draft_changed(
        &mut self,
        started: Option<Instant>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.warnings = self.draft.readability_issues();
        let draft = self.draft;
        self.preview_body
            .update(cx, |body, cx| body.set_palette(draft, cx));
        preview_theme_draft(&self.owner, draft, started, window, cx);
    }

    /// Replace every token, as Reset to base and a base change do.
    fn set_palette(&mut self, palette: Palette, window: &mut Window, cx: &mut Context<Self>) {
        let started = trace_stamp();
        self.draft = palette;
        for index in 0..self.rows.len() {
            let kind = self.rows[index].kind;
            let color = palette.get(kind);
            self.rows[index].invalid = false;
            let hex = self.rows[index].hex.clone();
            hex.update(cx, |input, cx| {
                input.set_value(custom::format_hex(color), window, cx)
            });
            self.sync_picker(kind, color, window, cx);
        }
        self.draft_changed(started, window, cx);
        cx.notify();
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        self.pending_base = None;
        self.set_palette(self.base.palette(), window, cx);
    }

    /// Choose a new base. An unedited draft follows it; after edits the form
    /// asks before replacing the draft tokens.
    fn choose_base(&mut self, base: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        if base == self.base {
            self.pending_base = None;
        } else if self.draft == self.base.palette() && self.rows.iter().all(|row| !row.invalid) {
            self.base = base;
            self.pending_base = None;
            self.set_palette(base.palette(), window, cx);
        } else {
            self.pending_base = Some(base);
        }
        cx.notify();
    }

    /// Answer the base-change question: both answers adopt the base.
    fn resolve_base(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(base) = self.pending_base.take() else {
            return;
        };
        // The answered question leaves the tree with the focused button; hand
        // focus back to Base, the tab stop before Keep colors, while the
        // rendered frame still has the question. Replace colors is one further.
        if self.keep_focus.contains_focused(window, cx) {
            window.focus_prev(cx);
        } else if self.replace_focus.contains_focused(window, cx) {
            window.focus_prev(cx);
            window.focus_prev(cx);
        }
        self.base = base;
        if replace {
            self.set_palette(base.palette(), window, cx);
        }
        cx.notify();
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_save() {
            return;
        }
        let editing = self.editing;
        let theme = CustomTheme {
            id: editing.unwrap_or_default(),
            name: self.name.read(cx).value().trim().to_owned(),
            base: self.base,
            palette: self.draft,
        };
        let form = cx.entity().downgrade();
        let result = save_theme_from_editor(&self.owner, theme, editing, form, window, cx);
        match result {
            Ok(()) => {
                self.pending = true;
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    /// Cancel, Escape and closing the dialog: drop the draft and re-apply the
    /// saved selection. Refused while a save is in flight.
    pub fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.pending || !self.visible {
            return false;
        }
        self.visible = false;
        close_theme_editor(&self.owner, window, cx);
        true
    }

    /// Reset to base on the left; the save error, Cancel and Save on the right.
    /// The form's last row, 16 px under the body: a save error that wraps
    /// makes the row taller and the body, which shrinks first, gives up the
    /// room. The dialog clips its body to the body's bounds, so the row keeps
    /// a focused button's ring room under the buttons; the 16 px above and
    /// the body's side padding already hold it.
    fn render_footer(&self, p: Palette, cx: &Context<Self>) -> AnyElement {
        let form = cx.entity();
        let reset = form.clone();
        let cancel = form.clone();
        let save = form.clone();
        let confirm = form;
        let (reset_focus, cancel_focus, save_focus) = (
            self.reset_focus.clone(),
            self.cancel_focus.clone(),
            self.save_focus.clone(),
        );
        div()
            .debug_selector(|| "theme-editor-footer".into())
            .w_full()
            .flex_shrink_0()
            .mt(px(16.))
            .pb(appearance::button_ring_room(cx))
            .flex()
            .items_center()
            .gap_2()
            // Return on a footer button is the dialog's Confirm; the form
            // activates the focused button instead of letting on_ok save.
            .on_action(move |_: &Confirm, window, cx| {
                confirm.update(cx, |form, cx| form.confirm_pressed(window, cx))
            })
            .child(
                div().track_focus(&reset_focus).child(
                    button("theme-editor-reset", "Reset to base", "", false)
                        .secondary()
                        .debug_selector(|| "theme-editor-reset".into())
                        .disabled(self.pending)
                        .accessibility_label(format!("Reset every color to {}", self.base.label()))
                        .on_click(move |_, window, cx| {
                            reset.update(cx, |form, cx| form.reset(window, cx))
                        }),
                ),
            )
            .child(div().flex_1())
            .children(self.error.clone().map(|error| {
                native_accessibility::static_text(
                    div()
                        .id("theme-editor-error")
                        .debug_selector(|| "theme-editor-error".into()),
                    error.clone(),
                )
                .min_w_0()
                .max_w(px(420.))
                .text_size(appearance::ui_text(12.))
                .text_color(rgb(p.warning))
                .child(error)
            }))
            .when(self.pending, |footer| {
                footer.child(
                    div()
                        .text_size(appearance::ui_text(12.))
                        .text_color(rgb(p.muted))
                        .child("Saving…"),
                )
            })
            .child(
                div().track_focus(&cancel_focus).child(
                    button("theme-editor-cancel", "Cancel", "", false)
                        .secondary()
                        .debug_selector(|| "theme-editor-cancel".into())
                        .disabled(self.pending)
                        .on_click(move |_, window, cx| {
                            if cancel.update(cx, |form, cx| form.cancel(window, cx)) {
                                window.close_dialog(cx);
                            }
                        }),
                ),
            )
            .child(
                div().track_focus(&save_focus).child(
                    button("theme-editor-save", "Save", "", false)
                        .primary()
                        .debug_selector(|| "theme-editor-save".into())
                        .disabled(!self.can_save())
                        .on_click(move |_, window, cx| {
                            save.update(cx, |form, cx| form.submit(window, cx))
                        }),
                ),
            )
            .into_any_element()
    }

    fn render_header(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let form = cx.entity().downgrade();
        let current = self.base;
        let field_label = |text: &'static str| {
            div()
                .text_size(appearance::ui_text(12.))
                .text_color(rgb(p.text))
                .child(text)
        };
        div()
            .flex()
            .items_start()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(field_label("Name"))
                    .child(
                        div().debug_selector(|| "theme-editor-name".into()).child(
                            Input::new(&self.name)
                                .aria_label("Theme name")
                                .disabled(self.pending)
                                // Match the 28 px Base button beside it.
                                .min_h(appearance::ui_size(28.))
                                // The toolkit's focus border would hide the
                                // removed outline while the name is edited.
                                .when(self.name_error.is_some(), |input| {
                                    input.focus_ring(false).border_color(rgb(p.removed))
                                }),
                        ),
                    )
                    .children(self.name_error.clone().map(|error| {
                        native_accessibility::static_text(
                            div()
                                .id("theme-editor-name-error")
                                .debug_selector(|| "theme-editor-name-error".into()),
                            error.clone(),
                        )
                        .text_size(appearance::ui_text(11.))
                        .text_color(rgb(p.warning))
                        .child(error)
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(field_label("Base"))
                    .child(
                        self.owner.build_base_menu(
                            Button::new("theme-editor-base")
                                .secondary()
                                .debug_selector(|| "theme-editor-base".into())
                                .h(appearance::ui_size(28.))
                                .w(Self::base_width())
                                .px(appearance::ui_size(10.))
                                .text_size(appearance::ui_text(12.))
                                .label(current.label())
                                .dropdown_caret(true)
                                .disabled(self.pending)
                                .accessibility_label(format!("Base theme: {}", current.label())),
                            Rc::new(move |mut menu, _, _| {
                                // As wide as the button; as tall as the window
                                // allows above the status bar, then scrolling,
                                // as every menu is.
                                menu = menu.min_w(Self::base_width());
                                for light in [true, false] {
                                    menu = menu.label(if light {
                                        "Light palettes"
                                    } else {
                                        "Dark palettes"
                                    });
                                    for choice in ThemeChoice::ALL
                                        .into_iter()
                                        .filter(|choice| choice.is_light() == light)
                                    {
                                        let form = form.clone();
                                        menu = menu.item(
                                            PopupMenuItem::new(choice.label())
                                                .checked(choice == current)
                                                .on_click(move |_, window, cx| {
                                                    let _ = form.update(cx, |form, cx| {
                                                        form.choose_base(choice, window, cx)
                                                    });
                                                }),
                                        );
                                    }
                                }
                                menu
                            }),
                        ),
                    ),
            )
            .into_any_element()
    }

    fn render_base_question(&self, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let base = self.pending_base?;
        let question = format!("Replace your edited colors with {}’s colors?", base.label());
        Some(
            div()
                .id("theme-editor-base-question")
                .p_2()
                .rounded(px(8.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.subtle))
                .flex()
                .items_center()
                .gap_2()
                .child(
                    native_accessibility::static_text(
                        div().id("theme-editor-base-question-text"),
                        question.clone(),
                    )
                    .flex_1()
                    .min_w_0()
                    .text_size(appearance::ui_text(12.))
                    .child(question),
                )
                .child(
                    div().track_focus(&self.keep_focus).child(
                        button("theme-editor-keep-colors", "Keep colors", "", false)
                            .secondary()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.resolve_base(false, window, cx)
                            })),
                    ),
                )
                .child(
                    div().track_focus(&self.replace_focus).child(
                        button("theme-editor-replace-colors", "Replace colors", "", false)
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.resolve_base(true, window, cx)
                            })),
                    ),
                )
                .into_any_element(),
        )
    }

    /// What a token row's name and description say whole where the row cuts
    /// them short.
    fn row_tooltip(kind: TokenKind) -> SharedString {
        format!("{} · {}", kind.label(), kind.description()).into()
    }

    fn render_row(
        &self,
        row: &TokenRow,
        flagged: bool,
        p: Palette,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let kind = row.kind;
        let color = self.draft.get(kind);
        let label = kind.label();
        let tooltip = Self::row_tooltip(kind);
        let trigger = row.picker.focus_handle(cx);
        let picker_ringed = self.focus_ring.shows(&trigger);
        div()
            .id(("theme-token", kind as usize))
            .debug_selector(move || format!("theme-token-{}", kind.key()))
            // As wide as the cached view's slot it is laid out in.
            .w_full()
            .h(appearance::ui_size(30.))
            // The scroll column shrinks to the window; rows keep their height.
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .child(
                // The name gives way for the row's controls, after the
                // description: at 18 pt in a 461 px window the row's fixed
                // columns ran 21 px past its content, under the scrollbar's
                // track and past the panel's clip, and cut the colour
                // picker's ring.
                div()
                    .id(("theme-token-name", kind as usize))
                    .debug_selector(move || format!("theme-token-name-{}", kind.key()))
                    .w(appearance::ui_size(128.))
                    .min_w_0()
                    .truncate()
                    .text_size(appearance::ui_text(12.))
                    .text_color(rgb(p.text))
                    .tooltip({
                        let tooltip = tooltip.clone();
                        move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx)
                    })
                    .child(label),
            )
            .child(
                div()
                    .id(("theme-token-description", kind as usize))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(appearance::ui_text(11.))
                    .text_color(rgb(p.muted))
                    .debug_selector(move || format!("theme-token-description-{}", kind.key()))
                    .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                    .child(kind.description()),
            )
            .children(if row.invalid {
                Some(native_accessibility::static_text(
                    invalid_glyph(p)
                        .id(("theme-token-invalid", kind as usize))
                        .debug_selector(move || format!("theme-token-invalid-{}", kind.key())),
                    format!("{label} value is not #rrggbb"),
                ))
            } else if flagged {
                Some(native_accessibility::static_text(
                    warning_glyph(p)
                        .id(("theme-token-warning", kind as usize))
                        .debug_selector(move || format!("theme-token-warning-{}", kind.key())),
                    format!("{label} has a readability warning"),
                ))
            } else {
                None
            })
            .child(
                div()
                    // Without a glyph the swatch keeps the glyph's 14 px slot
                    // and the row gap before it as its own margin, so nothing
                    // moves when a glyph appears and the row lays out one node
                    // less.
                    .when(!row.invalid && !flagged, |swatch| {
                        swatch.ml(appearance::ui_size(14.) + window.rem_size() * 0.5)
                    })
                    .size(appearance::ui_size(16.))
                    .flex_shrink_0()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(color)),
            )
            .child(
                // The field takes its authored width, its shrink and the mono
                // face through the kit Input's own style refinement, so the
                // row lays out no wrapper around it.
                Input::new(&row.hex)
                    .small()
                    .w(Self::hex_width())
                    .flex_shrink_0()
                    .font_family(mono())
                    .disabled(self.pending)
                    .aria_label(if row.invalid {
                        format!("{label} color, invalid: use #rrggbb")
                    } else {
                        format!("{label} color")
                    })
                    // The toolkit's focus border would hide the removed
                    // outline while the field is edited.
                    .when(row.invalid, |input| {
                        input.focus_ring(false).border_color(rgb(p.removed))
                    }),
            )
            .child(
                // The toolkit trigger paints no focus indicator of its own, and
                // its swatch would vanish on a matching background: a 1 px
                // border edge at rest, the 2 px accent ring while it holds
                // keyboard focus.
                div()
                    .debug_selector(move || format!("theme-token-picker-{}", kind.key()))
                    .key_context(PICKER_CONTEXT)
                    .on_action({
                        let trigger = trigger.clone();
                        move |_: &NextPickerStop, window, cx| {
                            step_in_picker(&trigger, true, window, cx)
                        }
                    })
                    .on_action(move |_: &PreviousPickerStop, window, cx| {
                        step_in_picker(&trigger, false, window, cx)
                    })
                    .rounded(px(7.))
                    .map(|ring| {
                        if picker_ringed {
                            ring.border_2().border_color(rgb(p.accent))
                        } else {
                            ring.border_1().border_color(rgb(p.border)).p(px(1.))
                        }
                    })
                    .child(
                        ColorPicker::new(&row.picker)
                            .small()
                            .anchor(Anchor::TopRight)
                            .accessibility_label(format!("Choose the {label} color"))
                            // The open popover is named by the color it
                            // sets, as the row's hex field is.
                            .popover_label(format!("{label} color")),
                    ),
            )
            .into_any_element()
    }

    /// A column's always-visible scrollbar (`DESIGN.md`: a bounded scrolling
    /// area shows one), in the track the column reserves at its right edge.
    /// The wrapper marks the track for tests; the scrollbar positions itself
    /// over the tracked container.
    fn render_scrollbar(scroll: &ScrollHandle, id: &'static str) -> AnyElement {
        div()
            .debug_selector(move || id.into())
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(Scrollbar::width())
            .child(
                Scrollbar::vertical(scroll)
                    .id(id)
                    .mode(ScrollbarMode::Always),
            )
            .into_any_element()
    }

    fn render_warnings(&self, p: Palette, window: &Window) -> AnyElement {
        let count = self.warnings.len();
        let focused = self.warnings_focus.is_focused(window);
        // The group sits between the scrolling column and its warnings, and
        // AccessKit compares a child with its nearest clipping parent alone,
        // so the group clips its warnings: those below the column's edge
        // leave the tree with the part of the group the window does not draw.
        native_accessibility::clips_children(
            div()
                .id("theme-editor-warnings")
                .debug_selector(|| "theme-editor-warnings".into())
                // A tab stop after the last row: the list is content, not a
                // control, but focusing it scrolls it into view.
                .track_focus(&self.warnings_focus)
                .role(Role::Group)
                .aria_label(format!(
                    "Readability, {}",
                    gitturtle_ui::counted(count, "warning", "warnings")
                ))
                .rounded(px(8.))
                .border_1()
                .border_color(transparent_black())
                .when(focused, |list| list.border_color(rgb(p.accent)))
                .p_1()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(appearance::ui_text(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text))
                        .child("Readability")
                        .when(count > 0, |heading| {
                            heading.child(
                                div()
                                    .text_color(rgb(p.muted))
                                    .font_weight(FontWeight::NORMAL)
                                    .child(gitturtle_ui::counted(count, "warning", "warnings")),
                            )
                        }),
                )
                .when(count == 0, |list| {
                    list.child(
                        div()
                            .debug_selector(|| "theme-editor-no-warnings".into())
                            .text_size(appearance::ui_text(11.))
                            .text_color(rgb(p.muted))
                            .child(NO_READABILITY_WARNINGS),
                    )
                })
                .children(self.warnings.iter().enumerate().map(|(index, issue)| {
                    let text = issue.to_string();
                    native_accessibility::static_text(
                        div()
                            .id(("theme-warning", index))
                            .debug_selector(move || format!("theme-warning-{index}")),
                        text.clone(),
                    )
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(warning_glyph(p))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(appearance::ui_text(11.))
                            .line_height(relative(1.4))
                            .text_color(rgb(p.text))
                            .child(text),
                    )
                }))
                .when(count > 0, |list| {
                    list.child(
                        div()
                            .text_size(appearance::ui_text(11.))
                            .text_color(rgb(p.muted))
                            .child("Warnings do not prevent saving."),
                    )
                }),
        )
        .into_any_element()
    }
}

impl Render for ThemeForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.renders += 1;
        }
        let p = palette(cx);
        let viewport = window.viewport_size();
        let wide = viewport.width >= appearance::ui_size(1060.);
        self.hand_over_warnings(wide, window);
        self.wide = wide;
        // A picker a press has just opened holds focus in its popover, which
        // the column counts as its row's once a frame has drawn it: its
        // trigger comes into view in this frame, the popover's first.
        if let Some(row) = self.rows.iter().find(|row| row.picker.read(cx).is_open()) {
            self.column
                .reveal_opener(&row.picker.focus_handle(cx), window, cx);
        }
        // A control focus has moved onto, or a resize has cut, comes into
        // view in this frame: a row's, or the Readability list in its column.
        self.column.reveal(window, cx);
        if wide {
            self.side.reveal(window, cx);
        }
        let max_height = Self::max_height(window, cx);
        // Group labels and rows are direct children of the scroll container,
        // which keeps where each lies (`ScrollHandle::bounds_for_item`).
        let mut entries: Vec<AnyElement> = Vec::with_capacity(Self::TOKEN_ENTRIES + 2);
        for (index, group) in TokenGroup::ALL.into_iter().enumerate() {
            entries.push(
                div()
                    .id(("theme-group", index))
                    .debug_selector(move || format!("theme-group-{index}"))
                    .h(appearance::ui_size(22.))
                    .flex_shrink_0()
                    .when(index > 0, |label| label.mt_2())
                    .flex()
                    .items_end()
                    .pb_1()
                    .text_size(appearance::ui_text(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(p.muted))
                    .child(group.label())
                    .into_any_element(),
            );
            entries.extend(
                self.rows
                    .iter()
                    .filter(|row| row.kind.group() == group)
                    .map(|row| self.column_row(row, window, cx)),
            );
        }
        let name = self.name.read(cx).value().trim().to_owned();
        // The settings-card miniature at the picker card's own height, so the
        // draft previews with the picker's proportions.
        let preview = div()
            .debug_selector(|| "theme-editor-preview".into())
            .h(appearance::ui_size(132.))
            .flex_shrink_0()
            .p(px(2.))
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(p.border))
            .overflow_hidden()
            .child(settings_widgets::theme_preview(
                &self.preview_body,
                self.draft,
                if name.is_empty() {
                    "Untitled theme".to_owned()
                } else {
                    name
                },
                format!("Based on {}", self.base.label()),
                false,
                0,
                p,
            ));
        let warnings = self.render_warnings(p, window);
        // The body shrinks to what the capped form leaves; the columns stretch
        // to the body and scroll within it.
        let body = if wide {
            // The side column scrolls on its own. While it overflows (past
            // about seventeen warnings at 1,440 × 900) it gains the scrollbar
            // in a track added at its right edge, so its 300 px content keeps
            // its width and a frame without overflow is unchanged. The last
            // layout decides, and the column's prepaint asks for the next
            // frame when this one laid it out the other way (a notify during
            // a draw requests no frame).
            let side_overflows = self.side.scroll().max_offset().y > Pixels::ZERO;
            let side_track = if side_overflows {
                Scrollbar::width()
            } else {
                Pixels::ZERO
            };
            let form = cx.entity().downgrade();
            let side_scroll = self.side.scroll().clone();
            // Records the focus this frame drew with, after the list has
            // reported.
            let side_observed = self.side.observe();
            let warnings = self.report_warnings(&self.side, warnings, cx);
            div()
                .relative()
                .flex()
                .flex_1()
                .min_h_0()
                .gap_5()
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(native_accessibility::clips_children(
                            div()
                                // Records the focus this frame drew with,
                                // after every row has reported.
                                .on_children_prepainted(self.column.observe())
                                .id("theme-editor-body")
                                .debug_selector(|| "theme-editor-body".into())
                                .flex_1()
                                .min_h_0()
                                // The scrollbar paints an absolute overlay;
                                // reserve its track so the thumb never
                                // covers the pickers.
                                .pr(Scrollbar::width())
                                .overflow_y_scroll()
                                .track_scroll(self.column.scroll())
                                .flex()
                                .flex_col()
                                .children(entries),
                        ))
                        .child(Self::render_scrollbar(
                            self.column.scroll(),
                            "theme-editor-scrollbar",
                        )),
                )
                .child(native_accessibility::clips_children(
                    div()
                        .on_children_prepainted(move |bounds, window, cx| {
                            if (side_scroll.max_offset().y > Pixels::ZERO) != side_overflows {
                                let form = form.clone();
                                window.on_next_frame(move |_, cx| {
                                    form.update(cx, |_, cx| cx.notify()).ok();
                                });
                            }
                            side_observed(bounds, window, cx);
                        })
                        .id("theme-editor-side")
                        .debug_selector(|| "theme-editor-side".into())
                        .w(px(300.) + side_track)
                        .pr(side_track)
                        .flex_shrink_0()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(self.side.scroll())
                        // The focus ring's room under the list, which its
                        // reveal leaves below it (`report_warnings`).
                        .pb(appearance::button_ring_room(cx))
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(preview)
                        .child(warnings),
                ))
                .when(side_overflows, |body| {
                    body.child(Self::render_scrollbar(
                        self.side.scroll(),
                        "theme-editor-side-scrollbar",
                    ))
                })
                .into_any_element()
        } else {
            entries.push(preview.mt_5().into_any_element());
            entries.push(
                self.report_warnings(&self.column, warnings, cx)
                    .mt_4()
                    .into_any_element(),
            );
            let column_observed = self.column.observe();
            // The side column draws nothing while stacked, and records so.
            let side_observed = self.side.observe();
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(native_accessibility::clips_children(
                    div()
                        .on_children_prepainted(move |bounds, window, cx| {
                            column_observed(bounds, window, cx);
                            side_observed(Vec::new(), window, cx);
                        })
                        .id("theme-editor-body")
                        .debug_selector(|| "theme-editor-body".into())
                        .flex_1()
                        .min_h_0()
                        .pr(Scrollbar::width())
                        // The focus ring's room under the Readability list,
                        // its last entry, which its reveal leaves below it.
                        .pb(appearance::button_ring_room(cx))
                        .overflow_y_scroll()
                        .track_scroll(self.column.scroll())
                        .flex()
                        .flex_col()
                        .children(entries),
                ))
                .child(Self::render_scrollbar(
                    self.column.scroll(),
                    "theme-editor-scrollbar",
                ))
                .into_any_element()
        };
        #[cfg(any(test, feature = "test-support"))]
        let paint_stamp = {
            let form = cx.entity().downgrade();
            Some(
                canvas(
                    |_, _, _| (),
                    move |_, _, _, cx| {
                        let _ = form.update(cx, |form, _| form.painted = Some(Instant::now()));
                    },
                )
                .w(px(0.))
                .h(px(0.))
                .into_any_element(),
            )
        };
        #[cfg(not(any(test, feature = "test-support")))]
        let paint_stamp: Option<AnyElement> = None;
        // The cap holds the footer too: the content above it shrinks, by its
        // scrolling body, to what the footer leaves.
        div()
            .id("theme-editor")
            .debug_selector(|| "theme-editor".into())
            .max_h(max_height)
            .flex()
            .flex_col()
            .on_action(
                cx.listener(|this, _: &Confirm, window, cx| this.confirm_pressed(window, cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.render_header(p, cx))
                    .children(self.render_base_question(p, cx))
                    .child(body),
            )
            .child(self.render_footer(p, cx))
            .children(paint_stamp)
            // After the rows: each hex field's view node is registered here,
            // outside its cached row (`TokenRowView`).
            .children(
                self.rows
                    .iter()
                    .map(|row| settings_widgets::ViewNodeAnchor::new(row.hex.entity_id())),
            )
    }
}

#[cfg(test)]
#[path = "theme_editor_tests/mod.rs"]
pub(crate) mod theme_editor_tests;
