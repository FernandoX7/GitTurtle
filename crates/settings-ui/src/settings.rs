//! Settings page view, sections, controls, and picker card management.

use crate::settings_widgets::{
    CARD_GROUP, CardKey, CardLayer, CardProbe, CardShared, CardSlot, CardSlots, DisplaySetting,
    FOLLOW_SYSTEM, PageStep, Prepainted, ThemeCard, ThemeCardBody, ThemePreviewBody,
    ViewNodeAnchor, field_description, focused_theme_card, on_title_line, read_setting_text, rem,
    says_why, setting_description, settings_field, settings_section, switch_row, wrapping_row,
};
use crate::theme_editor::{self, ThemeEditorHost};
use gitturtle_core::GitProfile;
use gitturtle_prefs::{
    self as preferences, AppSettings, CustomCommand, CustomCommandScope, DiffAlgorithmPref,
    DisplayChoice,
    columns::{ColumnId, ColumnSettings},
};
use gitturtle_ui::{
    LABEL_INSET,
    a11y::{self as native_accessibility, DrawnButton as _, LiveRegion as _},
    appearance::{
        self, CodeFont as _, Density, ThemeChoice, ThemeSelectionExt as _,
        custom::{CustomTheme, ThemeSelection},
        palette,
    },
    controls::{button, ghost_pull, icon, refusing},
    copy_feedback,
    focus_ring::FocusRing,
    in_frame::in_frame,
    menu::AppMenu as _,
    scroll_cue::{bordered_in_place, dialog_footer},
};
use gpui_kit::{
    component::{
        Disableable, Icon, Selectable, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        input::{Input, InputState, Textarea, TextareaState},
        menu::PopupMenuItem,
        tooltip::Tooltip,
    },
    prelude::FluentBuilder,
    *,
};
use std::{path::PathBuf, rc::Rc};

#[cfg(test)]
#[path = "settings_tests.rs"]
mod settings_tests;

pub const REOPEN_LAST: &str = "Restore repository tabs on startup";
pub const PROJECT_PANE: &str = "Show the project list";
/// The project list switch's description where the window draws the pane,
/// or it is off; where the window holds it back, the switch says why instead.
pub const PROJECT_PANE_DESCRIPTION: &str =
    "Keep a pane on the far left to jump between known projects and sort them into groups.";
/// Why History's Subject column cannot be hidden, as the pill beside its
/// checkbox says.
pub const ALWAYS_SHOWN: &str = "Always shown";

pub type ThemePreviewList = Vec<(ThemeSelection, Entity<ThemePreviewBody>)>;
pub type ThemeCardBodyList = Vec<(ThemeSelection, Entity<ThemeCardBody>)>;
pub type ThemeCardFocusList = Vec<(ThemeSelection, FocusHandle)>;

pub struct ThemeCardStore<'a> {
    pub ready: &'a mut bool,
    pub custom_themes: &'a mut Vec<CustomTheme>,
    pub previews: &'a mut ThemePreviewList,
    pub bodies: &'a mut ThemeCardBodyList,
    pub focus: &'a mut ThemeCardFocusList,
}

/// Settings-only views and text fields, created lazily on first entry to
/// Settings so cold startup into a repository allocates none of them.
pub struct SettingsUi {
    pub page: Entity<SettingsPage>,
    pub branch: Entity<InputState>,
    pub editor: Entity<InputState>,
    pub terminal: Entity<InputState>,
    pub identity_name: Entity<InputState>,
    pub identity_email: Entity<InputState>,
}

impl SettingsUi {
    pub fn new(
        host: Rc<dyn SettingsHost>,
        settings: &AppSettings,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let identity_name = cx.new(|cx| InputState::new(window, cx).placeholder("Your name"));
        let identity_email =
            cx.new(|cx| InputState::new(window, cx).placeholder("you@example.com"));
        let default_branch = settings.default_branch.clone();
        let branch = cx.new(|cx| InputState::new(window, cx).default_value(default_branch));
        let external_editor = settings.external_editor.clone();
        let editor = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(external_editor)
                .placeholder(if cfg!(target_os = "macos") {
                    "Visual Studio Code"
                } else {
                    "code"
                })
        });
        let external_terminal = settings.external_terminal.clone();
        let terminal = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(external_terminal)
                .placeholder(if cfg!(target_os = "macos") {
                    "Terminal"
                } else {
                    "ghostty"
                })
        });
        let page = cx.new(|cx| {
            SettingsPage::new(
                host,
                [&branch, &editor, &terminal, &identity_name, &identity_email],
                cx,
            )
        });
        Self {
            page,
            branch,
            editor,
            terminal,
            identity_name,
            identity_email,
        }
    }
}

/// Plain snapshot of updater state rendered in the Settings -> Updates section.
#[derive(Clone, Default)]
pub struct UpdatesSnapshot {
    pub version: &'static str,
    pub build_number: u64,
    pub install_label: String,
    pub can_self_update: bool,
    pub can_check_manually: bool,
    pub uses_sparkle: bool,
    pub draining_for_restart: bool,
    pub is_busy: bool,
    pub is_dev_build: bool,
    pub is_custom_or_dev: bool,
    pub is_system_read_only: bool,
    pub can_review: bool,
    pub can_cancel: bool,
    pub auto_check_updates: bool,
    pub auto_install_on_quit: bool,
    pub last_checked: String,
    pub status_summary: String,
    pub managed_command: Option<&'static str>,
    pub ready_on_quit: Option<(String, u64)>,
    pub store_corrupt: Option<String>,
    pub store_path: Option<String>,
    pub reset_error: Option<String>,
    pub reset_in_flight: bool,
    pub revision_count: u64,
}

/// Snapshot of host state consumed to render the Settings page in a frame.
pub struct SettingsRenderSnapshot {
    pub settings: AppSettings,
    pub custom_themes: Vec<CustomTheme>,
    pub picker_cards: CardSlots,
    pub theme_previews: ThemePreviewList,
    pub theme_card_bodies: ThemeCardBodyList,
    pub theme_card_focus: ThemeCardFocusList,
    pub focus_ring: FocusRing,
    pub theme_editor: theme_editor::State,
    pub operation_error: Option<String>,
    pub busy: bool,
    pub looks_busy: bool,
    pub status: String,
    pub profile: Option<GitProfile>,
    pub loaded_identity: Option<GitProfile>,
    pub identity_wait: Option<&'static str>,
    pub repository: Option<(PathBuf, String)>,
    pub marked: bool,
    pub project_pane_held_back: bool,
    pub project_pane_held_back_description: &'static str,
    pub unavailable_reason: &'static str,
    pub unavailable_way_back: &'static str,
    pub macos_terminals: &'static [(&'static str, &'static str)],
    pub updates: UpdatesSnapshot,
    pub branch_input: Entity<InputState>,
    pub editor_input: Entity<InputState>,
    pub terminal_input: Entity<InputState>,
    pub identity_name_input: Entity<InputState>,
    pub identity_email_input: Entity<InputState>,
}

impl SettingsRenderSnapshot {
    pub fn page_key(&self) -> PageKey {
        PageKey {
            error: self.operation_error.clone(),
            busy: self.busy,
            looks_busy: self.looks_busy,
            status: self.status.clone(),
            profile: self.profile.clone(),
            identity_loaded: self.loaded_identity.is_some(),
            identity_wait: self.identity_wait,
            repository: self.repository.clone(),
            marked: self.marked,
            code_font: self.settings.code_font.clone(),
            diff_word_wrap: self.settings.diff_word_wrap,
            tab_width: self.settings.tab_width,
            diff_algorithm: self.settings.diff_algorithm,
            custom_commands: self.settings.custom_commands.clone(),
            updater_revision: self.updates.revision_count,
        }
    }
}

/// The state the Settings page shows that is changed outside its own sites.
#[derive(Clone, PartialEq)]
pub struct PageKey {
    pub error: Option<String>,
    pub busy: bool,
    pub looks_busy: bool,
    pub status: String,
    pub profile: Option<GitProfile>,
    pub identity_loaded: bool,
    pub identity_wait: Option<&'static str>,
    pub repository: Option<(PathBuf, String)>,
    pub marked: bool,
    pub code_font: String,
    pub diff_word_wrap: bool,
    pub tab_width: u8,
    pub diff_algorithm: DiffAlgorithmPref,
    pub custom_commands: Vec<CustomCommand>,
    pub updater_revision: u64,
}

/// Host capabilities required by [`SettingsPage`], [`render_settings`], and
/// [`render_columns_controls`].
pub trait SettingsHost: 'static {
    fn prepare_render(&self, window: &Window, cx: &mut App) -> Option<SettingsRenderSnapshot>;
    fn theme_editor_host(&self) -> Rc<dyn ThemeEditorHost>;
    fn set_density(&self, density: Density, window: &mut Window, cx: &mut App);
    fn set_follow_system(&self, checked: bool, window: &mut Window, cx: &mut App);
    fn set_system_accent(&self, checked: bool, window: &mut Window, cx: &mut App);
    fn set_system_code_font(&self, checked: bool, window: &mut Window, cx: &mut App);
    fn choose_text_size(&self, code: bool, size: u8, window: &mut Window, cx: &mut App);
    fn choose_display(
        &self,
        setting: DisplaySetting,
        choice: DisplayChoice,
        window: &mut Window,
        cx: &mut App,
    );
    fn choose_theme(&self, theme: ThemeSelection, window: &mut Window, cx: &mut App);
    fn set_code_font(&self, font: String, window: &mut Window, cx: &mut App);
    fn set_tab_width(&self, width: u8, window: &mut Window, cx: &mut App);
    fn set_diff_word_wrap(&self, wrap: bool, window: &mut Window, cx: &mut App);
    fn set_diff_algorithm(&self, alg: DiffAlgorithmPref, window: &mut Window, cx: &mut App);
    fn set_graph_spacing(&self, spacing: u8, window: &mut Window, cx: &mut App);
    fn set_column_visible(&self, id: ColumnId, visible: bool, window: &mut Window, cx: &mut App);
    fn reset_columns(&self, window: &mut Window, cx: &mut App);
    fn save_external_editor(&self, window: &mut Window, cx: &mut App);
    fn save_external_terminal(&self, window: &mut Window, cx: &mut App);
    fn select_external_terminal_preset(
        &self,
        value: &'static str,
        window: &mut Window,
        cx: &mut App,
    );
    fn set_reopen_last(&self, checked: bool, window: &mut Window, cx: &mut App);
    fn switch_project_pane(&self, checked: bool, window: &mut Window, cx: &mut App);
    fn save_default_branch(&self, window: &mut Window, cx: &mut App);
    fn save_identity(&self, window: &mut Window, cx: &mut App);
    fn reset_identity_edits(&self, window: &mut Window, cx: &mut App);
    fn open_profiles(&self, window: &mut Window, cx: &mut App);
    fn show_projects(&self, window: &mut Window, cx: &mut App);
    fn remove_custom_command(&self, id: &str, window: &mut Window, cx: &mut App);
    fn save_custom_command(
        &self,
        command: CustomCommand,
        window: &mut Window,
        cx: &mut App,
    ) -> anyhow::Result<()>;
    fn tab_theme_rows(&self, forward: bool, window: &mut Window, cx: &mut App) -> bool;
    fn field_enter(&self, event: &KeyDownEvent, window: &mut Window, cx: &mut App);
    fn save_preferences(&self, window: &mut Window, cx: &mut App);
    fn check_for_updates(&self, window: &mut Window, cx: &mut App);
    fn review_update(&self, uses_sparkle: bool, window: &mut Window, cx: &mut App);
    fn cancel_update(&self, cx: &mut App);
    fn reset_corrupt_updater_store(&self, cx: &mut App);
    fn set_auto_check_updates(&self, checked: bool, cx: &mut App);
    fn set_auto_install_on_quit(&self, checked: bool, cx: &mut App);
    fn record_card_names(&self, _names: Vec<(String, String)>, _cx: &App) {}
    fn record_follow_system_row(&self, _row: (bool, bool, SharedString), _cx: &App) {}
}

/// The Settings page as its own view.
pub struct SettingsPage {
    host: Rc<dyn SettingsHost>,
    pub seen: Option<PageKey>,
    #[cfg(any(test, feature = "test-support"))]
    pub renders: usize,
    _subscriptions: Vec<Subscription>,
}

impl SettingsPage {
    pub fn new(
        host: Rc<dyn SettingsHost>,
        inputs: [&Entity<InputState>; 5],
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            host,
            seen: None,
            #[cfg(any(test, feature = "test-support"))]
            renders: 0,
            _subscriptions: inputs
                .into_iter()
                .map(|input| cx.observe(input, |_, _, cx| cx.notify()))
                .collect(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn renders(&self) -> usize {
        self.renders
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.renders += 1;
        }
        let Some(snapshot) = self.host.prepare_render(window, cx) else {
            return div().into_any_element();
        };
        self.seen = Some(snapshot.page_key());
        let host = Rc::clone(&self.host);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                in_frame(move |bounds, window, cx| {
                    render_settings(&host, &snapshot, bounds.size.width, window, cx)
                })
                .named("settings-page"),
            )
            .into_any_element()
    }
}

/// The page element for `GitTurtle::render` / `Root`: [`SettingsPage`], cached
/// so a frame that alters nothing on it replays its layout and paint.
pub fn settings_page_element(
    ui: &SettingsUi,
    picker_cards: &CardSlots,
    window: &Window,
) -> AnyElement {
    let page = if window.is_a11y_active() {
        ui.page.clone().into_any_element()
    } else {
        ui.page
            .clone()
            .cached(StyleRefinement::default().size_full())
            .into_any_element()
    };
    let anchors = [
        ui.editor.entity_id(),
        ui.terminal.entity_id(),
        ui.branch.entity_id(),
        ui.identity_name.entity_id(),
        ui.identity_email.entity_id(),
    ];
    div()
        .size_full()
        .child(page)
        .children(anchors.map(ViewNodeAnchor::new))
        .child(CardLayer {
            slots: picker_cards.clone(),
        })
        .into_any_element()
}

pub fn notify_settings_page(ui: Option<&SettingsUi>, cx: &mut App) {
    if let Some(ui) = ui {
        App::notify(cx, ui.page.entity_id());
    }
}

pub fn scroll_settings_page(
    ui: Option<&SettingsUi>,
    theme_editor: &theme_editor::State,
    step: PageStep,
    cx: &mut App,
) {
    let page = theme_editor.page_scroll();
    let offset = page.offset();
    let bottom = -page.max_offset().y;
    let y = match step {
        PageStep::Up => offset.y + page.bounds().size.height * 0.85,
        PageStep::Down => offset.y - page.bounds().size.height * 0.85,
        PageStep::Top => Pixels::ZERO,
        PageStep::Bottom => bottom,
    };
    page.set_offset(point(offset.x, y.max(bottom).min(Pixels::ZERO)));
    notify_settings_page(ui, cx);
}

pub fn settings_first_control(
    settings: &AppSettings,
    focus_handles: &ThemeCardFocusList,
    theme_editor: &theme_editor::State,
    app_focus: &FocusHandle,
    cx: &mut App,
) -> FocusHandle {
    if !follows_desktop_theme(settings, cx) {
        return theme_editor.page().focus("follow-system", cx);
    }
    let selected = settings.theme.on_desktop(cx);
    focus_handles
        .iter()
        .find_map(|(drawn, focus)| (*drawn == selected).then(|| focus.clone()))
        .unwrap_or_else(|| app_focus.clone())
}

pub fn ensure_theme_cards(store: ThemeCardStore<'_>, cx: &mut App) {
    if *store.ready {
        return;
    }
    *store.previews = ThemeChoice::ALL
        .into_iter()
        .map(|choice| (ThemeSelection::BuiltIn(choice), choice.palette()))
        .chain(
            store
                .custom_themes
                .iter()
                .map(|theme| (ThemeSelection::Custom(theme.id), theme.palette)),
        )
        .map(|(selection, palette)| (selection, cx.new(|_| ThemePreviewBody::new(palette))))
        .collect();
    *store.bodies = store
        .previews
        .iter()
        .map(|(selection, miniature)| {
            let miniature = miniature.entity_id();
            (*selection, cx.new(|_| ThemeCardBody::new(miniature)))
        })
        .collect();
    *store.focus = ThemeChoice::ALL
        .into_iter()
        .map(ThemeSelection::BuiltIn)
        .chain(
            store
                .custom_themes
                .iter()
                .map(|theme| ThemeSelection::Custom(theme.id)),
        )
        .map(|selection| (selection, cx.focus_handle()))
        .collect();
    *store.ready = true;
    #[cfg(target_os = "linux")]
    {
        let _ = sync_omarchy_card(store, cx);
    }
}

pub fn set_custom_themes(
    store: ThemeCardStore<'_>,
    themes: Vec<CustomTheme>,
    ui: Option<&SettingsUi>,
    cx: &mut App,
) {
    if !*store.ready {
        *store.custom_themes = themes;
        notify_settings_page(ui, cx);
        return;
    }
    let kept = |drawn: &ThemeSelection| match drawn {
        ThemeSelection::BuiltIn(_) | ThemeSelection::Omarchy => true,
        ThemeSelection::Custom(id) => themes.iter().any(|theme| theme.id == *id),
    };
    store.previews.retain(|(drawn, _)| kept(drawn));
    store.focus.retain(|(drawn, _)| kept(drawn));
    store.bodies.retain(|(drawn, _)| kept(drawn));
    for theme in &themes {
        let selection = ThemeSelection::Custom(theme.id);
        let palette = theme.palette;
        let retained = store
            .previews
            .iter()
            .find_map(|(drawn, body)| (*drawn == selection).then(|| body.clone()));
        let miniature = match retained {
            Some(body) => {
                body.update(cx, |body, cx| body.set_palette(palette, cx));
                body.entity_id()
            }
            None => {
                let body = cx.new(|_| ThemePreviewBody::new(palette));
                let miniature = body.entity_id();
                store.previews.push((selection, body));
                miniature
            }
        };
        if !store.bodies.iter().any(|(drawn, _)| *drawn == selection) {
            store
                .bodies
                .push((selection, cx.new(|_| ThemeCardBody::new(miniature))));
        }
        if !store.focus.iter().any(|(drawn, _)| *drawn == selection) {
            store.focus.push((selection, cx.focus_handle()));
        }
    }
    *store.custom_themes = themes;
    notify_settings_page(ui, cx);
}

#[cfg(target_os = "linux")]
pub fn sync_omarchy_card(
    store: ThemeCardStore<'_>,
    cx: &mut App,
) -> Option<appearance::omarchy::Card> {
    let card = appearance::omarchy::card(cx)?;
    if !*store.ready {
        return Some(card);
    }
    let selection = ThemeSelection::Omarchy;
    let retained = store
        .previews
        .iter()
        .find_map(|(drawn, body)| (*drawn == selection).then(|| body.clone()));
    match retained {
        Some(body) => body.update(cx, |body, cx| body.set_palette(card.palette, cx)),
        None => {
            let body = cx.new(|_| ThemePreviewBody::new(card.palette));
            let miniature = body.entity_id();
            store.previews.push((selection, body));
            store
                .bodies
                .push((selection, cx.new(|_| ThemeCardBody::new(miniature))));
            store.focus.push((selection, cx.focus_handle()));
        }
    }
    Some(card)
}

pub fn selected_theme_card(
    settings: &AppSettings,
    custom_themes: &[CustomTheme],
    cx: &App,
) -> Option<ThemeSelection> {
    let selected = settings
        .theme
        .on_desktop(cx)
        .resolve(custom_themes)
        .selection;
    (!settings.follow_system || selected == ThemeSelection::Omarchy).then_some(selected)
}

pub fn follows_desktop_theme(settings: &AppSettings, cx: &App) -> bool {
    settings.theme.on_desktop(cx) == ThemeSelection::Omarchy
}

pub fn theme_card_body(
    bodies: &ThemeCardBodyList,
    selection: ThemeSelection,
) -> &Entity<ThemeCardBody> {
    bodies
        .iter()
        .find_map(|(drawn, body)| (*drawn == selection).then_some(body))
        .expect("every built-in and every saved custom theme has a card body")
}

pub fn theme_preview_body(
    previews: &ThemePreviewList,
    selection: ThemeSelection,
) -> &Entity<ThemePreviewBody> {
    previews
        .iter()
        .find_map(|(drawn, body)| (*drawn == selection).then_some(body))
        .expect("every built-in and every saved custom theme has a retained miniature")
}

pub fn theme_card_focus(
    focus_handles: &ThemeCardFocusList,
    selection: ThemeSelection,
) -> &FocusHandle {
    focus_handles
        .iter()
        .find_map(|(drawn, focus)| (*drawn == selection).then_some(focus))
        .expect("every built-in and every saved custom theme has a picker card")
}

fn desktop_theme_cards(
    settings: &AppSettings,
    bodies: &ThemeCardBodyList,
    cx: &App,
) -> Vec<ThemeCard> {
    #[cfg(target_os = "linux")]
    if let Some(card) = appearance::omarchy::card(cx)
        && (card.offered || follows_desktop_theme(settings, cx))
        && bodies
            .iter()
            .any(|(drawn, _)| *drawn == ThemeSelection::Omarchy)
    {
        return vec![ThemeCard {
            selection: ThemeSelection::Omarchy,
            palette: card.palette,
            name: "Omarchy".into(),
            description: card.description.into(),
            warnings: 0,
            detail: Some(card.status.into()),
            accessible_name: Some(card.accessible_name.into()),
            tag: card.unavailable.then(|| "Unavailable".into()),
            wrap: true,
        }];
    }
    let _ = (settings, bodies, cx);
    Vec::new()
}

fn theme_card_groups(
    settings: &AppSettings,
    custom_themes: &[CustomTheme],
    theme_editor: &theme_editor::State,
    bodies: &ThemeCardBodyList,
    cx: &App,
) -> [(&'static str, &'static str, Vec<ThemeCard>); 4] {
    let built_in = |light: bool| {
        ThemeChoice::ALL
            .into_iter()
            .filter(|choice| choice.is_light() == light)
            .map(|choice| ThemeCard {
                selection: ThemeSelection::BuiltIn(choice),
                palette: choice.palette(),
                name: choice.label().into(),
                description: choice.description().into(),
                warnings: 0,
                detail: None,
                accessible_name: None,
                tag: None,
                wrap: false,
            })
            .collect::<Vec<_>>()
    };
    let warnings = theme_editor.warning_counts(custom_themes);
    let custom = custom_themes
        .iter()
        .zip(warnings)
        .map(|(theme, warnings)| ThemeCard {
            selection: ThemeSelection::Custom(theme.id),
            palette: theme.palette,
            name: theme.name.clone().into(),
            description: format!("Based on {}", theme.base.label()).into(),
            warnings,
            detail: None,
            accessible_name: None,
            tag: None,
            wrap: false,
        })
        .collect::<Vec<_>>();
    [
        (
            "desktop",
            "Desktop",
            desktop_theme_cards(settings, bodies, cx),
        ),
        ("light", "Light palettes", built_in(true)),
        ("dark", "Dark palettes", built_in(false)),
        ("custom", "Your themes", custom),
    ]
}

pub fn sync_theme_cards(
    ready: bool,
    settings: &AppSettings,
    custom_themes: &[CustomTheme],
    theme_editor: &theme_editor::State,
    bodies: &ThemeCardBodyList,
    cx: &mut App,
) {
    if !ready {
        return;
    }
    let active = palette(cx);
    let selected = selected_theme_card(settings, custom_themes, cx);
    for (_, _, cards) in theme_card_groups(settings, custom_themes, theme_editor, bodies, cx) {
        for card in cards {
            let key = CardKey {
                wrap: card.wrap,
                ..CardKey::new(
                    card.palette,
                    card.name,
                    card.description,
                    card.warnings,
                    card.tag,
                    selected == Some(card.selection),
                    active,
                )
            };
            theme_card_body(bodies, card.selection)
                .update(cx, |body, cx| body.set_key(key, active, cx));
        }
    }
}

fn keep_in_view<'a>(
    theme_editor: &'a theme_editor::State,
    focus: Vec<Option<FocusHandle>>,
    cx: &App,
) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static + use<'a> {
    theme_editor
        .page()
        .controls(focus, appearance::button_ring_room(cx))
}

fn keep_row_in_view(
    theme_editor: &theme_editor::State,
    focus: &[FocusHandle],
    cx: &App,
) -> (impl Prepainted, impl Prepainted) {
    let page = theme_editor.page();
    let room = appearance::button_ring_room(cx);
    let row = page.group(focus.to_vec(), room);
    let segment = page.controls(focus.iter().cloned().map(Some).collect(), room);
    let view = page.scroll().clone();
    let segments = Rc::new(std::cell::RefCell::new(Vec::new()));
    let drawn = segments.clone();
    (
        move |bounds: Vec<Bounds<Pixels>>, window: &mut Window, cx: &mut App| {
            let segments = drawn.take();
            let Some(bounds) = bounds.into_iter().next() else {
                return;
            };
            if bounds.size.height + room * 2. <= view.bounds().size.height {
                row(vec![bounds], window, cx);
            } else {
                segment(segments, window, cx);
            }
        },
        move |bounds: Vec<Bounds<Pixels>>, _: &mut Window, _: &mut App| {
            *segments.borrow_mut() = bounds;
        },
    )
}

pub fn column_checkbox(index: usize, id: ColumnId, visible: bool) -> Checkbox {
    Checkbox::new(("history-column", index))
        .label(id.label())
        .checked(visible)
        .disabled(id == ColumnId::Subject)
        .when(id == ColumnId::Subject, |checkbox| {
            checkbox.aria_description(ALWAYS_SHOWN)
        })
}

pub fn render_columns_controls(
    host: &Rc<dyn SettingsHost>,
    settings: &AppSettings,
    theme_editor: &theme_editor::State,
    in_settings: bool,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let focus =
        |id: ElementId, cx: &mut App| in_settings.then(|| theme_editor.page().focus(id, cx));
    let keep = |handles: Vec<Option<FocusHandle>>, cx: &App| {
        in_settings.then(|| keep_in_view(theme_editor, handles, cx))
    };
    let (less, more, reset) = (
        focus("graph-spacing-less".into(), cx),
        focus("graph-spacing-more".into(), cx),
        focus("reset-history-columns".into(), cx),
    );
    let graph_spacing = settings.graph_spacing;
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .text_size(appearance::ui_text(12.))
                .line_height(relative(1.5))
                .text_color(rgb(p.muted))
                .child("Choose what appears in history. Drag a column divider to resize; scroll horizontally when your columns need more room."),
        )
        .child(
            div()
                .debug_selector(|| "graph-spacing-row".into())
                .flex()
                .items_start()
                .flex_wrap()
                .gap_2()
                .child(setting_description(
                    "Graph lane spacing",
                    "Distinct lanes keep this spacing; wide histories scroll horizontally.",
                    cx,
                ))
                .child({
                    let h_less = Rc::clone(host);
                    let h_more = Rc::clone(host);
                    let steppers = div()
                        .when_some(
                            keep(vec![less.clone(), None, more.clone()], cx),
                            |steppers, reveal| steppers.on_children_prepainted(reveal),
                        )
                        .debug_selector(|| "graph-spacing-controls".into())
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            button("graph-spacing-less", "−", "", false)
                                .when_some(less.as_ref(), |button, focus| button.track_focus(focus))
                                .accessibility_label("Decrease graph lane spacing")
                                .disabled(graph_spacing <= 12)
                                .on_click(move |_, window, cx| {
                                    h_less.set_graph_spacing(
                                        graph_spacing.saturating_sub(2).max(12),
                                        window,
                                        cx,
                                    );
                                }),
                        )
                        .child(
                            div()
                                .min_w(px(38.))
                                .text_center()
                                .child(format!("{graph_spacing} px")),
                        )
                        .child(
                            button("graph-spacing-more", "+", "", false)
                                .when_some(more.as_ref(), |button, focus| button.track_focus(focus))
                                .accessibility_label("Increase graph lane spacing")
                                .disabled(graph_spacing >= 32)
                                .on_click(move |_, window, cx| {
                                    h_more.set_graph_spacing(
                                        (graph_spacing + 2).min(32),
                                        window,
                                        cx,
                                    );
                                }),
                        );
                    if in_settings {
                        on_title_line(steppers, rem() * 0.75, cx).into_any_element()
                    } else {
                        steppers.into_any_element()
                    }
                }),
        )
        .children(ColumnId::ALL.into_iter().enumerate().map(|(index, id)| {
            let setting = settings.columns.get(id);
            let column = focus(("history-column", index).into(), cx);
            let h_col = Rc::clone(host);
            let current_visible = setting.visible;
            div()
                .debug_selector(move || format!("history-column-row-{index}"))
                .when_some(keep(vec![column.clone()], cx), |row, reveal| {
                    row.on_children_prepainted(reveal)
                })
                .flex()
                .items_center()
                .gap_3()
                .min_h(appearance::ui_size(32.))
                .child(
                    column_checkbox(index, id, setting.visible)
                        .when_some(column.as_ref(), |checkbox, focus| {
                            checkbox.track_focus(focus)
                        })
                        .on_click(move |checked: &bool, window, cx| {
                            if current_visible != *checked {
                                h_col.set_column_visible(id, *checked, window, cx);
                            }
                        }),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .rounded(px(5.))
                        .bg(rgb(p.canvas))
                        .text_size(appearance::ui_text(11.))
                        .text_color(rgb(p.muted))
                        .child(if id == ColumnId::Subject {
                            ALWAYS_SHOWN.to_owned()
                        } else {
                            format!("{:.0} px", setting.width)
                        }),
                )
        }))
        .child(
            div()
                .when_some(keep(vec![reset.clone()], cx), |row, reveal| {
                    row.on_children_prepainted(reveal)
                })
                .pt_2()
                .child({
                    let h_reset = Rc::clone(host);
                    let is_default = settings.columns == ColumnSettings::default();
                    button(
                        "reset-history-columns",
                        "Reset column layout",
                        "refresh",
                        false,
                    )
                    .when_some(reset.as_ref(), |button, focus| button.track_focus(focus))
                    .disabled(is_default)
                    .on_click(move |_, window, cx| {
                        if !is_default {
                            h_reset.reset_columns(window, cx);
                        }
                    })
                }),
        )
        .into_any_element()
}

pub fn open_custom_command_editor_dialog(
    host: Rc<dyn SettingsHost>,
    existing: Option<CustomCommand>,
    window: &mut Window,
    cx: &mut App,
) {
    let is_edit = existing.is_some();
    let initial = existing.unwrap_or_default();
    let initial_id = if initial.id.is_empty() {
        format!(
            "cmd-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_millis())
        )
    } else {
        initial.id.clone()
    };
    let name_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("Run unit tests")
            .default_value(initial.name.clone())
    });
    let program_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("Executable name or path (no shell)")
            .default_value(initial.program.clone())
    });
    let args_input = cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder("One argument per line (e.g. {repo}, {branch}, {commit}, {path})")
            .default_value(initial.args.join("\n"))
    });
    let scopes_state = Rc::new(std::cell::RefCell::new(if initial.scopes.is_empty() {
        vec![CustomCommandScope::Repository]
    } else {
        initial.scopes.clone()
    }));
    let confirm_state = Rc::new(std::cell::Cell::new(initial.confirm));
    let preserved_repository_path = initial.repository_path;
    let error_slot: Rc<std::cell::RefCell<Option<String>>> = Rc::new(std::cell::RefCell::new(None));
    name_input.focus_handle(cx).focus(window, cx);
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        let labels = appearance::labels(cx);
        let name_input = name_input.clone();
        let program_input = program_input.clone();
        let args_input = args_input.clone();
        let submit_name = name_input.clone();
        let submit_program = program_input.clone();
        let submit_args = args_input.clone();
        let scopes_state = Rc::clone(&scopes_state);
        let submit_scopes = Rc::clone(&scopes_state);
        let confirm_state = Rc::clone(&confirm_state);
        let submit_confirm = Rc::clone(&confirm_state);
        let preserved_repository_path = preserved_repository_path.clone();
        let error_slot = Rc::clone(&error_slot);
        let submit_error = Rc::clone(&error_slot);
        let host = Rc::clone(&host);
        let id = initial_id.clone();
        let current_scopes = scopes_state.borrow().clone();
        let confirm_checked = confirm_state.get();
        let current_error = error_slot.borrow().clone();
        dialog
            .title(if is_edit {
                "Edit custom command"
            } else {
                "Add custom command"
            })
            .width(appearance::dialog_width(px(540.), window))
            .max_h(appearance::dialog_max_height(
                window,
                crate::theme_editor::status_bar_top(window),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child("Name")
                            .child(Input::new(&name_input).aria_label("Command name")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child("Program (invoked directly, never via a shell)")
                            .child(Input::new(&program_input).aria_label("Program executable")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child("Arguments (one per line)")
                            .child(
                                Textarea::new(&args_input)
                                    .h(px(88.))
                                    .aria_label("Arguments, one per line"),
                            ),
                    )
                    .child(div().flex().flex_col().gap_1().child("Available in").child(
                        div().flex().flex_wrap().gap_1().children(
                            CustomCommandScope::ALL.into_iter().map(|scope| {
                                let active = current_scopes.contains(&scope);
                                let scopes_state = Rc::clone(&scopes_state);
                                button(
                                    ("custom-cmd-scope", scope as usize),
                                    scope.label(),
                                    "",
                                    active,
                                )
                                .toggled(active)
                                .on_click(move |_, window, _| {
                                    let mut list = scopes_state.borrow_mut();
                                    if let Some(pos) = list.iter().position(|s| *s == scope) {
                                        if list.len() > 1 {
                                            list.remove(pos);
                                        }
                                    } else {
                                        list.push(scope);
                                    }
                                    window.refresh();
                                })
                            }),
                        ),
                    ))
                    .child(
                        Checkbox::new("custom-cmd-confirm")
                            .label("Ask for confirmation before running")
                            .checked(confirm_checked)
                            .on_click(move |checked, window, _| {
                                confirm_state.set(*checked);
                                window.refresh();
                            }),
                    )
                    .when_some(current_error, |col, err| {
                        col.child(
                            div()
                                .id("custom-cmd-error")
                                .alert(err.clone())
                                .text_size(appearance::ui_text(11.))
                                .text_color(rgb(labels.warning))
                                .child(err),
                        )
                    }),
            )
            .footer(dialog_footer("Save command", Some("Cancel")))
            .on_ok(move |_, window, cx| {
                let args: Vec<String> = submit_args
                    .read(cx)
                    .value()
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(ToOwned::to_owned)
                    .collect();
                let command = CustomCommand {
                    id: id.clone(),
                    name: submit_name.read(cx).value().trim().to_owned(),
                    program: submit_program.read(cx).value().trim().to_owned(),
                    args,
                    scopes: submit_scopes.borrow().clone(),
                    repository_path: preserved_repository_path.clone(),
                    confirm: submit_confirm.get(),
                };
                match host.save_custom_command(command, window, cx) {
                    Ok(()) => true,
                    Err(err) => {
                        *submit_error.borrow_mut() = Some(err.to_string());
                        window.refresh();
                        false
                    }
                }
            })
    });
}

fn render_display_setting(
    host: &Rc<dyn SettingsHost>,
    snapshot: &SettingsRenderSnapshot,
    setting: DisplaySetting,
    narrow: bool,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let choice = setting.choice(&snapshot.settings);
    let asks = setting.asks(native_accessibility::display_preferences(cx));
    let reserve = setting.descriptions().map(SharedString::from);
    let key = setting.key();
    let focus: Vec<_> = (0..DisplayChoice::ALL.len())
        .map(|index| snapshot.theme_editor.page().focus((key, index), cx))
        .collect();
    let (row_in_view, segments_drawn) = keep_row_in_view(&snapshot.theme_editor, &focus, cx);
    let segments = div()
        .debug_selector(move || format!("{key}-segments"))
        .on_children_prepainted(segments_drawn)
        .flex()
        .flex_shrink_0()
        .gap_1()
        .p_1()
        .rounded(px(8.))
        .bg(rgb(p.canvas))
        .children(
            DisplayChoice::ALL
                .into_iter()
                .enumerate()
                .map(|(index, option)| {
                    let host = Rc::clone(host);
                    crate::settings_widgets::display_segment(
                        setting,
                        index,
                        option == choice,
                        &focus[index],
                    )
                    .on_click(move |_, window, cx| {
                        host.choose_display(setting, option, window, cx);
                    })
                }),
        );
    div()
        .on_children_prepainted(row_in_view)
        .child(
            div()
                .debug_selector(move || format!("{key}-row"))
                .flex()
                .items_start()
                .justify_between()
                .gap_3()
                .when(narrow, |row| row.flex_col())
                .pt_4()
                .border_t_1()
                .border_color(rgb(p.border))
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .map(|text| if narrow { text.w_full() } else { text.flex_1() })
                        .child(read_setting_text(
                            setting.title(),
                            &setting.description(choice, asks).into(),
                            &reserve,
                            cx,
                        )),
                )
                .child(if narrow {
                    segments.into_any_element()
                } else {
                    on_title_line(segments, rem(), cx).into_any_element()
                }),
        )
        .into_any_element()
}

fn render_code_font_setting(
    host: &Rc<dyn SettingsHost>,
    snapshot: &SettingsRenderSnapshot,
    cx: &mut App,
) -> Option<AnyElement> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (host, snapshot, cx);
        None
    }
    #[cfg(target_os = "linux")]
    {
        use gitturtle_ui::desktop_text::{self, SystemCodeFont};
        let bundled = gitturtle_ui::mono();
        let focus = snapshot
            .theme_editor
            .page()
            .focus("settings-system-code-font", cx);
        let off: SharedString = format!(
            "Code uses the bundled {bundled}. Turn on to use fontconfig's monospace font when it is fixed-width."
        )
        .into();
        let pending: SharedString = "Looking up the desktop's monospace font…".into();
        let description = match desktop_text::system_code_font(cx) {
            SystemCodeFont::Off => off.clone(),
            SystemCodeFont::Pending => pending.clone(),
            SystemCodeFont::Loaded(family) => {
                format!("Code uses {family}, the desktop's monospace font.").into()
            }
            SystemCodeFont::Unavailable(reason) => {
                format!("{reason} Code uses the bundled {bundled}.").into()
            }
        };
        let host = Rc::clone(host);
        let current = snapshot.settings.system_code_font;
        Some(
            div()
                .debug_selector(|| "code-font-setting".into())
                .child(
                    div()
                        .on_children_prepainted(keep_in_view(
                            &snapshot.theme_editor,
                            vec![Some(focus.clone())],
                            cx,
                        ))
                        .debug_selector(|| "code-font-switch".into())
                        .child(
                            switch_row(
                                "settings-system-code-font",
                                "Use the desktop's monospace font",
                                "Use the desktop's monospace font for code",
                                description,
                                &[off, pending],
                                cx,
                            )
                            .track_focus(&focus)
                            .checked(current)
                            .on_click(
                                move |checked: &bool, window, cx| {
                                    if current != *checked {
                                        host.set_system_code_font(*checked, window, cx);
                                    }
                                },
                            ),
                        ),
                )
                .into_any_element(),
        )
    }
}

fn render_text_size_setting(
    host: &Rc<dyn SettingsHost>,
    snapshot: &SettingsRenderSnapshot,
    code: bool,
    cx: &mut App,
) -> AnyElement {
    let (label, explanation, value, bounds, default) = if code {
        (
            "Code text size",
            "Diffs, source, gutters, and conflict content.",
            snapshot.settings.code_text_size,
            appearance::CODE_TEXT_RANGE,
            appearance::DEFAULT_CODE_TEXT_SIZE,
        )
    } else {
        (
            "Interface text size",
            "Lists, controls, dialogs, and navigation.",
            snapshot.settings.interface_text_size,
            appearance::INTERFACE_TEXT_RANGE,
            appearance::DEFAULT_INTERFACE_TEXT_SIZE,
        )
    };
    let p = palette(cx);
    let index = usize::from(code);
    let page = snapshot.theme_editor.page();
    let decrease = page.focus(("text-size-decrease", index), cx);
    let increase = page.focus(("text-size-increase", index), cx);
    let reset = page.focus(("text-size-reset", index), cx);
    let h_dec = Rc::clone(host);
    let h_inc = Rc::clone(host);
    let h_res = Rc::clone(host);
    div()
        .debug_selector(move || {
            format!(
                "text-size-setting-{}",
                if code { "code" } else { "interface" }
            )
        })
        .flex()
        .flex_col()
        .gap_3()
        .child(
            wrapping_row(
                div().debug_selector(move || {
                    format!("text-size-row-{}", if code { "code" } else { "interface" })
                }),
                setting_description(label, explanation, cx),
                div()
                    .debug_selector(move || {
                        format!(
                            "text-size-controls-{}",
                            if code { "code" } else { "interface" }
                        )
                    })
                    .on_children_prepainted(keep_in_view(
                        &snapshot.theme_editor,
                        vec![
                            Some(decrease.clone()),
                            None,
                            Some(increase.clone()),
                            Some(reset.clone()),
                        ],
                        cx,
                    ))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new(("text-size-decrease", usize::from(code)))
                            .track_focus(&decrease)
                            .debug_selector(move || {
                                format!(
                                    "text-size-decrease-{}",
                                    if code { "code" } else { "interface" }
                                )
                            })
                            .small()
                            .ghost()
                            .label("−")
                            .accessibility_label(format!("Decrease {}", label.to_lowercase()))
                            .disabled(value <= *bounds.start())
                            .on_click(move |_, window, cx| {
                                h_dec.choose_text_size(code, value.saturating_sub(1), window, cx);
                            }),
                    )
                    .child(
                        native_accessibility::static_text(
                            div().id(("text-size-value", usize::from(code))),
                            format!("{label}, {value} points"),
                        )
                        .min_w(appearance::ui_size(42.))
                        .text_center()
                        .text_size(appearance::ui_text(12.))
                        .child(format!("{value} pt")),
                    )
                    .child(
                        Button::new(("text-size-increase", usize::from(code)))
                            .track_focus(&increase)
                            .small()
                            .ghost()
                            .label("+")
                            .accessibility_label(format!("Increase {}", label.to_lowercase()))
                            .disabled(value >= *bounds.end())
                            .on_click(move |_, window, cx| {
                                h_inc.choose_text_size(code, value.saturating_add(1), window, cx);
                            }),
                    )
                    .child(
                        Button::new(("text-size-reset", usize::from(code)))
                            .track_focus(&reset)
                            .small()
                            .ghost()
                            .label("Reset")
                            .accessibility_label(format!(
                                "Reset {} to {default} points",
                                label.to_lowercase()
                            ))
                            .disabled(value == default)
                            .on_click(move |_, window, cx| {
                                h_res.choose_text_size(code, default, window, cx);
                            }),
                    ),
                rem() * 1.5,
                rem(),
                cx,
            )
            .ghost_lead(rem() * 0.5),
        )
        .child(
            div()
                .w_full()
                .p_3()
                .rounded(px(6.))
                .bg(rgb(p.canvas))
                .text_color(rgb(p.text))
                .when(code, |el| {
                    el.code_font(cx).text_size(appearance::code_text())
                })
                .when(!code, |el| el.text_size(appearance::ui_text(12.)))
                .child(if code {
                    "let changes = repository.status();  // 🐢"
                } else {
                    "Review changes · Keep your place · Find files"
                }),
        )
        .into_any_element()
}

fn render_code_diff_controls(
    host: &Rc<dyn SettingsHost>,
    snapshot: &SettingsRenderSnapshot,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let active_font = if snapshot.settings.code_font.trim().is_empty() {
        format!(
            "Default ({})",
            gpui_kit::component::Theme::global(cx).mono_font_family
        )
    } else {
        snapshot.settings.code_font.clone()
    };
    let page = snapshot.theme_editor.page();
    let font_focus = page.focus("settings-code-font-picker", cx);
    let wrap_focus = page.focus("settings-diff-word-wrap", cx);
    let wrap_desc: SharedString = "Soft-wrap long lines in unified diff and source views.".into();
    let font_host = Rc::clone(host);
    let current_code_font = snapshot.settings.code_font.clone();
    let font_picker_a11y = format!("Code font family: {active_font}");
    let h_wrap = Rc::clone(host);
    let wrap_checked = snapshot.settings.diff_word_wrap;
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_size(appearance::ui_text(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .child("Code font family"),
                        )
                        .child(
                            div()
                                .text_size(appearance::ui_text(11.))
                                .text_color(rgb(p.muted))
                                .child("Choose any installed monospace font."),
                        ),
                )
                .child(
                    div()
                        .on_children_prepainted(keep_in_view(
                            &snapshot.theme_editor,
                            vec![Some(font_focus.clone())],
                            cx,
                        ))
                        .child(
                            button("settings-code-font-picker", active_font, "", false)
                                .track_focus(&font_focus)
                                .accessibility_label(font_picker_a11y)
                                .debug_selector(|| "settings-code-font-picker".into())
                                .app_menu(move |mut menu, _, cx| {
                                    let h_default = Rc::clone(&font_host);
                                    let selected_default = current_code_font.trim().is_empty();
                                    menu = menu.item(
                                        PopupMenuItem::new("Default")
                                            .checked(selected_default)
                                            .on_click(move |_, window, cx| {
                                                h_default.set_code_font(String::new(), window, cx);
                                            }),
                                    );
                                    static MONO_FONTS: std::sync::OnceLock<Vec<String>> =
                                        std::sync::OnceLock::new();
                                    let families = MONO_FONTS.get_or_init(|| {
                                        let mut all = cx.text_system().all_font_names();
                                        all.sort_unstable();
                                        all.dedup();
                                        let mut mono: Vec<String> = all
                                            .iter()
                                            .filter(|name| {
                                                let lower = name.to_lowercase();
                                                lower.contains("mono")
                                                    || lower.contains("code")
                                                    || lower.contains("console")
                                                    || lower.contains("courier")
                                                    || lower.contains("menlo")
                                                    || lower.contains("monaco")
                                                    || lower.contains("sf mono")
                                                    || lower.contains("fira")
                                                    || lower.contains("jetbrains")
                                                    || lower.contains("iosevka")
                                                    || lower.contains("hack")
                                                    || lower.contains("cascadia")
                                                    || lower.contains("inconsolata")
                                                    || lower.contains("meslo")
                                                    || lower.contains("berkeley")
                                                    || lower.contains("victor")
                                                    || lower.contains("commit")
                                                    || lower.contains("maple")
                                                    || lower.contains("nerd")
                                            })
                                            .cloned()
                                            .collect();
                                        if mono.is_empty() {
                                            mono = all;
                                        }
                                        mono.truncate(60);
                                        mono
                                    });
                                    menu = menu.separator();
                                    for family in families {
                                        let checked = current_code_font == *family;
                                        let chosen = family.clone();
                                        let h_pick = Rc::clone(&font_host);
                                        menu = menu.item(
                                            PopupMenuItem::new(family.clone())
                                                .checked(checked)
                                                .on_click(move |_, window, cx| {
                                                    h_pick.set_code_font(
                                                        chosen.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                }),
                                        );
                                    }
                                    menu
                                }),
                        ),
                )
                .child(native_accessibility::hidden_from_assistive_technology(
                    div()
                        .w_full()
                        .p_3()
                        .rounded(px(6.))
                        .bg(rgb(p.canvas))
                        .code_font(cx)
                        .text_size(appearance::code_text())
                        .text_color(rgb(p.text))
                        .child("0O 1lI -> != fn diff(a, b)"),
                    true,
                )),
        )
        .child({
            let tab_focuses: Vec<_> = preferences::ALLOWED_TAB_WIDTHS
                .into_iter()
                .map(|width| page.focus(("settings-tab-width", width as usize), cx))
                .collect();
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_size(appearance::ui_text(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .child("Tab width"),
                        )
                        .child(
                            div()
                                .text_size(appearance::ui_text(11.))
                                .text_color(rgb(p.muted))
                                .child("Spaces per tab stop in diffs and file previews."),
                        ),
                )
                .child(
                    div()
                        .on_children_prepainted(keep_in_view(
                            &snapshot.theme_editor,
                            tab_focuses.iter().cloned().map(Some).collect(),
                            cx,
                        ))
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(
                            preferences::ALLOWED_TAB_WIDTHS
                                .into_iter()
                                .zip(tab_focuses)
                                .map(|(width, focus)| {
                                    let active = snapshot.settings.tab_width == width;
                                    let h_tab = Rc::clone(host);
                                    button(
                                        ("settings-tab-width", width as usize),
                                        format!("{width} spaces"),
                                        "",
                                        active,
                                    )
                                    .track_focus(&focus)
                                    .accessibility_label(format!("Tab width: {width} spaces"))
                                    .debug_selector(move || format!("settings-tab-width-{width}"))
                                    .toggled(active)
                                    .on_click(
                                        move |_, window, cx| {
                                            h_tab.set_tab_width(width, window, cx);
                                        },
                                    )
                                }),
                        ),
                )
        })
        .child(
            div()
                .on_children_prepainted(keep_in_view(
                    &snapshot.theme_editor,
                    vec![Some(wrap_focus.clone())],
                    cx,
                ))
                .child(
                    switch_row(
                        "settings-diff-word-wrap",
                        "Wrap lines in diffs",
                        "Wrap long lines in unified diff and source views",
                        wrap_desc.clone(),
                        &[wrap_desc],
                        cx,
                    )
                    .track_focus(&wrap_focus)
                    .checked(wrap_checked)
                    .on_click(move |checked: &bool, window, cx| {
                        h_wrap.set_diff_word_wrap(*checked, window, cx);
                    }),
                ),
        )
        .child({
            let algo_focuses: Vec<_> = DiffAlgorithmPref::ALL
                .into_iter()
                .map(|alg| page.focus(("settings-diff-algorithm", alg as usize), cx))
                .collect();
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_size(appearance::ui_text(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .child("Diff algorithm"),
                        )
                        .child(
                            div()
                                .text_size(appearance::ui_text(11.))
                                .text_color(rgb(p.muted))
                                .child("Controls how GitTurtle matches changed hunks."),
                        ),
                )
                .child(
                    div()
                        .on_children_prepainted(keep_in_view(
                            &snapshot.theme_editor,
                            algo_focuses.iter().cloned().map(Some).collect(),
                            cx,
                        ))
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(DiffAlgorithmPref::ALL.into_iter().zip(algo_focuses).map(
                            |(alg, focus)| {
                                let active = snapshot.settings.diff_algorithm == alg;
                                let h_alg = Rc::clone(host);
                                button(
                                    ("settings-diff-algorithm", alg as usize),
                                    alg.label(),
                                    "",
                                    active,
                                )
                                .track_focus(&focus)
                                .accessibility_label(format!("Diff algorithm: {}", alg.label()))
                                .debug_selector(move || {
                                    format!(
                                        "settings-diff-algorithm-{}",
                                        alg.label().to_lowercase()
                                    )
                                })
                                .toggled(active)
                                .on_click(move |_, window, cx| {
                                    h_alg.set_diff_algorithm(alg, window, cx);
                                })
                            },
                        )),
                )
        })
        .into_any_element()
}

fn render_custom_commands_controls(
    host: &Rc<dyn SettingsHost>,
    snapshot: &SettingsRenderSnapshot,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let page = snapshot.theme_editor.page();
    let add_focus = page.focus("settings-add-custom-command", cx);
    let h_add = Rc::clone(host);
    div()
        .flex()
        .flex_col()
        .gap_3()
        .when(snapshot.settings.custom_commands.is_empty(), |col| {
            col.child(
                div()
                    .text_size(appearance::ui_text(12.))
                    .text_color(rgb(p.muted))
                    .child("No custom commands yet. Run scripts or linters with {repo}, {branch}, {commit}, or {path} arguments."),
            )
        })
        .children(snapshot.settings.custom_commands.iter().enumerate().map(|(ix, cmd)| {
            let edit_cmd = cmd.clone();
            let remove_id = cmd.id.clone();
            let scopes = cmd
                .scopes
                .iter()
                .map(|s| s.label())
                .collect::<Vec<_>>()
                .join(", ");
            let edit_focus = page.focus(("edit-custom-command", ix), cx);
            let remove_focus = page.focus(("remove-custom-command", ix), cx);
            let h_edit = Rc::clone(host);
            let h_remove = Rc::clone(host);
            div()
                .on_children_prepainted(keep_in_view(
                    &snapshot.theme_editor,
                    vec![None, Some(edit_focus.clone()), Some(remove_focus.clone())],
                    cx,
                ))
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .truncate()
                                .text_size(appearance::ui_text(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(cmd.name.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(appearance::ui_text(11.))
                                .text_color(rgb(p.muted))
                                .child(format!("{} · {scopes}", cmd.program)),
                        ),
                )
                .child(
                    button(("edit-custom-command", ix), "Edit…", "", false)
                        .track_focus(&edit_focus)
                        .accessibility_label(format!("Edit custom command {}", cmd.name))
                        .on_click(move |_, window, cx| {
                            open_custom_command_editor_dialog(
                                Rc::clone(&h_edit),
                                Some(edit_cmd.clone()),
                                window,
                                cx,
                            );
                        }),
                )
                .child(
                    button(("remove-custom-command", ix), "Remove", "", false)
                        .track_focus(&remove_focus)
                        .accessibility_label(format!("Remove custom command {}", cmd.name))
                        .on_click(move |_, window, cx| {
                            h_remove.remove_custom_command(&remove_id, window, cx);
                        }),
                )
        }))
        .child(
            div()
                .on_children_prepainted(keep_in_view(
                    &snapshot.theme_editor,
                    vec![Some(add_focus.clone())],
                    cx,
                ))
                .child(
                    button("settings-add-custom-command", "Add custom command…", "", false)
                        .track_focus(&add_focus)
                        .debug_selector(|| "settings-add-custom-command".into())
                        .on_click(move |_, window, cx| {
                            open_custom_command_editor_dialog(
                                Rc::clone(&h_add),
                                None,
                                window,
                                cx,
                            );
                        }),
                ),
        )
        .into_any_element()
}

fn render_updates_controls(
    host: &Rc<dyn SettingsHost>,
    snapshot: &SettingsRenderSnapshot,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let snap = &snapshot.updates;
    let page = snapshot.theme_editor.page();

    let check_focus = page.focus("settings-updates-check-now", cx);
    let review_focus = page.focus("settings-updates-review", cx);
    let cancel_focus = page.focus("settings-updates-cancel", cx);
    let copy_focus = page.focus("settings-updates-copy-cmd", cx);
    let reset_focus = page.focus("settings-updates-reset-store", cx);
    let auto_check_focus = page.focus("settings-updates-auto-check", cx);
    let auto_install_focus = page.focus("settings-updates-auto-install", cx);

    let is_corrupt = snap.store_corrupt.is_some();
    let is_dev_build = snap.is_dev_build;
    let check_disabled_reason = if is_corrupt {
        Some("Reset or repair updater-state.json first")
    } else if snap.draining_for_restart {
        Some("Finishing active work before restarting to update…")
    } else if snap.is_busy {
        Some("An update operation is already running")
    } else if is_dev_build {
        Some("Development build — updates disabled")
    } else if !snap.can_check_manually {
        Some("Update checks are currently unavailable")
    } else {
        None
    };

    let mut action_handles = vec![Some(check_focus.clone())];
    if snap.can_review {
        action_handles.push(Some(review_focus.clone()));
    }
    if snap.can_cancel {
        action_handles.push(Some(cancel_focus.clone()));
    }

    let auto_check_disabled = is_dev_build || is_corrupt || snap.draining_for_restart;
    let auto_check_description: SharedString = if is_corrupt {
        "Paused while updater-state.json is unreadable. Inspect or reset it above.".into()
    } else if is_dev_build {
        "Unavailable in unbundled development builds.".into()
    } else {
        "Checks the signed release feed once every 24 hours. Zero telemetry or system info is sent."
            .into()
    };

    let auto_install_needs_check: SharedString =
        "Enable automatic checks first to download verified updates for install on quit.".into();
    let auto_install_ready: SharedString =
        "Downloads and verifies updates in the background, installing cleanly the next time you quit."
            .into();
    let auto_install_disabled = !snap.can_self_update
        || !snap.auto_check_updates
        || is_corrupt
        || snap.draining_for_restart;
    let (auto_install_description, auto_install_reserve): (SharedString, Vec<SharedString>) =
        if is_corrupt {
            (
                "Paused while updater-state.json is unreadable.".into(),
                Vec::new(),
            )
        } else if is_dev_build {
            (
                "Available only for packaged application bundles.".into(),
                Vec::new(),
            )
        } else if snap.is_custom_or_dev {
            (
                "Available only for writable user-local installs (~/.local/bin/gitturtle).".into(),
                Vec::new(),
            )
        } else if snap.is_system_read_only {
            (
                "System or read-only installs cannot self-update automatically.".into(),
                Vec::new(),
            )
        } else if !snap.can_self_update {
            (
                "Managed installs update through your package manager instead of self-modifying."
                    .into(),
                Vec::new(),
            )
        } else if !snap.auto_check_updates {
            (
                auto_install_needs_check.clone(),
                vec![auto_install_needs_check, auto_install_ready],
            )
        } else {
            (
                auto_install_ready.clone(),
                vec![auto_install_needs_check, auto_install_ready],
            )
        };

    let uses_sparkle = snap.uses_sparkle;
    let version_line = format!("GitTurtle {} (build {})", snap.version, snap.build_number);
    let install_line = format!("Install: {}", snap.install_label);
    let h_check = Rc::clone(host);
    let h_review = Rc::clone(host);
    let h_cancel = Rc::clone(host);
    let h_reset = Rc::clone(host);
    let h_auto_check = Rc::clone(host);
    let h_auto_install = Rc::clone(host);

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .id("settings-updates-summary")
                .debug_selector(|| "settings-updates-summary".into())
                .rounded(px(8.))
                .bg(rgb(p.canvas))
                .p_3()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .text_size(appearance::ui_text(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.text))
                                .child(version_line),
                        )
                        .child(
                            div()
                                .debug_selector(|| "settings-updates-channel".into())
                                .flex_shrink_0()
                                .px_2()
                                .py(px(2.))
                                .rounded(px(6.))
                                .bg(rgb(p.selected))
                                .text_color(rgb(p.accent))
                                .text_size(appearance::ui_text(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .child("Stable"),
                        ),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_size(appearance::ui_text(11.))
                        .text_color(rgb(p.muted))
                        .child(install_line),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_size(appearance::ui_text(11.))
                        .text_color(rgb(p.muted))
                        .child(snap.last_checked.clone()),
                )
                .child(
                    div()
                        .debug_selector(|| "settings-updates-status".into())
                        .min_w_0()
                        .text_size(appearance::ui_text(11.))
                        .line_height(relative(1.45))
                        .text_color(rgb(p.muted))
                        .child(snap.status_summary.clone()),
                )
                .when_some(snap.ready_on_quit.as_ref(), |card, (clean_ver, build)| {
                    card.child(
                        div()
                            .debug_selector(|| "settings-updates-ready-on-quit".into())
                            .min_w_0()
                            .text_size(appearance::ui_text(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.accent))
                            .child(format!(
                                "Version {clean_ver} (build {build}) is ready to install on quit."
                            )),
                    )
                })
                .when_some(snap.managed_command, |card, cmd| {
                    let mark = copy_feedback::Mark::new("settings-updates-copy-cmd", cmd);
                    let copy_mark = mark.clone();
                    card.child(
                        div()
                            .on_children_prepainted(keep_in_view(
                                &snapshot.theme_editor,
                                vec![None, Some(copy_focus.clone())],
                                cx,
                            ))
                            .pt_1()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .debug_selector(move || {
                                        format!("settings-updates-command: {cmd}")
                                    })
                                    .flex_1()
                                    .min_w_0()
                                    .code_font(cx)
                                    .text_size(appearance::code_text())
                                    .text_color(rgb(p.text))
                                    .child(cmd),
                            )
                            .child(
                                copy_feedback::copy_button(
                                    mark,
                                    "Copy",
                                    "Copy update command",
                                    cx,
                                )
                                .track_focus(&copy_focus)
                                .debug_selector(|| "settings-updates-copy-cmd".into())
                                .flex_shrink_0()
                                .on_click(move |_, window, cx| {
                                    copy_feedback::copy(
                                        window,
                                        cx,
                                        Some(copy_mark.clone()),
                                        "update command",
                                        cmd.to_owned(),
                                    );
                                }),
                            ),
                    )
                }),
        )
        .when_some(snap.store_corrupt.as_ref(), |col, clean_corrupt| {
            let path_line = snap.store_path.as_ref().map(|path| format!("File: {path}"));
            let reset_error_line = snap
                .reset_error
                .as_ref()
                .map(|err| format!("Reset failed: {err}"));
            let reset_in_flight = snap.reset_in_flight;
            let reset_label = if reset_in_flight {
                "Resetting…"
            } else {
                "Reset Updater State"
            };
            let reset_keep = vec![Some(reset_focus.clone())];
            let h_reset = Rc::clone(&h_reset);
            col.child(
                div()
                    .debug_selector(|| "settings-updates-corrupt".into())
                    .rounded(px(8.))
                    .bg(rgb(p.removed_background))
                    .text_color(rgb(p.removed))
                    .p_3()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .text_size(appearance::ui_text(11.))
                    .line_height(relative(1.45))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Updater state file is unreadable"),
                    )
                    .child(
                        "The existing updater-state.json file was preserved intact on disk. Automatic update checks and self-updates are paused until you inspect or reset it.",
                    )
                    .child(div().min_w_0().child(clean_corrupt.clone()))
                    .when_some(path_line, |box_el, line| {
                        box_el.child(div().min_w_0().code_font(cx).child(line))
                    })
                    .when_some(reset_error_line, |box_el, line| {
                        box_el.child(
                            div()
                                .debug_selector(|| "settings-updates-reset-error".into())
                                .min_w_0()
                                .font_weight(FontWeight::MEDIUM)
                                .child(line),
                        )
                    })
                    .child(
                        div()
                            .on_children_prepainted(keep_in_view(
                                &snapshot.theme_editor,
                                reset_keep,
                                cx,
                            ))
                            .pt_1()
                            .child(
                                bordered_in_place(
                                    button(
                                        "settings-updates-reset-store",
                                        reset_label,
                                        "",
                                        false,
                                    ),
                                    appearance::ui_size(LABEL_INSET),
                                )
                                .disabled(reset_in_flight)
                                .track_focus(&reset_focus)
                                .debug_selector(|| "settings-updates-reset-store".into())
                                .on_click(move |_, _, cx| {
                                    if !reset_in_flight {
                                        h_reset.reset_corrupt_updater_store(cx);
                                    }
                                }),
                            ),
                    ),
            )
        })
        .child(
            div()
                .on_children_prepainted(keep_in_view(&snapshot.theme_editor, action_handles, cx))
                .w_full()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    says_why(
                        bordered_in_place(
                            button("settings-updates-check-now", "Check Now", "", false),
                            appearance::ui_size(LABEL_INSET),
                        )
                        .track_focus(&check_focus)
                        .debug_selector(|| "settings-updates-check-now".into())
                        .disabled(check_disabled_reason.is_some()),
                        "settings-updates-check-now",
                        "Check Now",
                        Some("Check for a newer signed release of GitTurtle"),
                        check_disabled_reason,
                    )
                    .on_click(move |_, window, cx| {
                        h_check.check_for_updates(window, cx);
                    }),
                )
                .when(snap.can_review, |row| {
                    let h_review = Rc::clone(&h_review);
                    row.child(
                        button("settings-updates-review", "Review Update…", "", false)
                            .track_focus(&review_focus)
                            .debug_selector(|| "settings-updates-review".into())
                            .on_click(move |_, window, cx| {
                                h_review.review_update(uses_sparkle, window, cx);
                            }),
                    )
                })
                .when(snap.can_cancel, |row| {
                    let h_cancel = Rc::clone(&h_cancel);
                    row.child(
                        button("settings-updates-cancel", "Cancel", "", false)
                            .track_focus(&cancel_focus)
                            .debug_selector(|| "settings-updates-cancel".into())
                            .on_click(move |_, _, cx| {
                                h_cancel.cancel_update(cx);
                            }),
                    )
                }),
        )
        .child(
            div()
                .on_children_prepainted(keep_in_view(
                    &snapshot.theme_editor,
                    vec![Some(auto_check_focus.clone())],
                    cx,
                ))
                .debug_selector(|| "settings-updates-auto-check-row".into())
                .child(
                    switch_row(
                        "settings-updates-auto-check",
                        "Check for updates automatically",
                        "Check for updates automatically",
                        auto_check_description,
                        &[],
                        cx,
                    )
                    .track_focus(&auto_check_focus)
                    .checked(snap.auto_check_updates)
                    .disabled(auto_check_disabled)
                    .on_click(move |checked: &bool, _, cx| {
                        h_auto_check.set_auto_check_updates(*checked, cx);
                    }),
                ),
        )
        .child(
            div()
                .on_children_prepainted(keep_in_view(
                    &snapshot.theme_editor,
                    vec![Some(auto_install_focus.clone())],
                    cx,
                ))
                .debug_selector(|| "settings-updates-auto-install-row".into())
                .child(
                    switch_row(
                        "settings-updates-auto-install",
                        "Download and install updates on quit",
                        "Download and install updates on quit",
                        auto_install_description,
                        &auto_install_reserve,
                        cx,
                    )
                    .track_focus(&auto_install_focus)
                    .checked(snap.auto_install_on_quit && snap.can_self_update)
                    .disabled(auto_install_disabled)
                    .on_click(move |checked: &bool, _, cx| {
                        h_auto_install.set_auto_install_on_quit(*checked, cx);
                    }),
                ),
        )
        .into_any_element()
}

fn desktop_theme_reason(p: appearance::Palette, cx: &App) -> Option<AnyElement> {
    #[cfg(target_os = "linux")]
    {
        let reason = appearance::omarchy::card(cx)?.reason?;
        Some(
            native_accessibility::static_text(
                div()
                    .id("settings-theme-omarchy-reason")
                    .debug_selector(|| "settings-theme-omarchy-reason".into()),
                reason.clone(),
            )
            .text_size(appearance::ui_text(12.))
            .text_color(rgb(p.muted))
            .line_clamp(2)
            .text_ellipsis()
            .child(reason)
            .into_any_element(),
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (p, cx);
        None
    }
}

fn theme_card_content(
    snapshot: &SettingsRenderSnapshot,
    card: &ThemeCard,
    active: appearance::Palette,
) -> [AnyElement; 2] {
    let shared = Rc::<CardShared>::default();
    [
        div()
            .size_full()
            .rounded(px(7.))
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .overflow_hidden()
            .bg(rgb(card.palette.canvas))
            .child(CardSlot {
                body: theme_card_body(&snapshot.theme_card_bodies, card.selection).clone(),
                miniature: theme_preview_body(&snapshot.theme_previews, card.selection).clone(),
                palette: card.palette,
                accent: active.accent,
                shared: Rc::clone(&shared),
                slots: snapshot.picker_cards.clone(),
            })
            .into_any_element(),
        div()
            .id("theme-card-pointer")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .group_hover(CARD_GROUP, |style| style.italic())
            .group_active(CARD_GROUP, |style| style.font_weight(FontWeight::BLACK))
            .child(CardProbe(shared))
            .into_any_element(),
    ]
}

fn theme_card(
    host: &Rc<dyn SettingsHost>,
    snapshot: &SettingsRenderSnapshot,
    card: &ThemeCard,
    selected: bool,
    p: appearance::Palette,
) -> Button {
    let selection = card.selection;
    let id = match selection {
        ThemeSelection::BuiltIn(choice) => ElementId::from(("settings-theme", choice as usize)),
        ThemeSelection::Custom(id) => ElementId::from(("settings-custom-theme", id as usize)),
        ThemeSelection::Omarchy => ElementId::from("settings-theme-omarchy"),
    };
    let selector = move || match selection {
        ThemeSelection::BuiltIn(choice) => format!("settings-theme-{}", choice as usize),
        ThemeSelection::Custom(id) => format!("settings-custom-theme-{id}"),
        ThemeSelection::Omarchy => "settings-theme-omarchy".into(),
    };
    let accessible_name = card
        .accessible_name
        .clone()
        .unwrap_or_else(|| format!("{} theme", card.name).into());
    let tooltip = if let Some(detail) = &card.detail {
        format!("{} · {detail}", card.name)
    } else if card.warnings == 0 {
        format!("{} · {}", card.name, card.description)
    } else {
        format!(
            "{} · {} · {}",
            card.name,
            card.description,
            gitturtle_ui::counted(card.warnings, "readability warning", "readability warnings")
        )
    };
    let host = Rc::clone(host);
    Button::new(id)
        .ghost()
        .group(CARD_GROUP)
        .debug_selector(selector)
        .accessibility_label(accessible_name)
        .track_focus(theme_card_focus(&snapshot.theme_card_focus, selection))
        .selected(selected)
        .toggled(selected)
        .tooltip(tooltip)
        .flex_1()
        .min_w_0()
        .h(appearance::ui_size(132.))
        .p(px(2.))
        .border_1()
        .border_color(rgb(if selected { p.accent } else { p.border }))
        .rounded(px(10.))
        .overflow_hidden()
        .children(theme_card_content(snapshot, card, p))
        .on_click(move |_, window, cx| {
            host.choose_theme(selection, window, cx);
        })
}

fn render_theme_picker(
    host: &Rc<dyn SettingsHost>,
    snapshot: &SettingsRenderSnapshot,
    columns: usize,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let selected = selected_theme_card(&snapshot.settings, &snapshot.custom_themes, cx);
    let focused = snapshot
        .theme_card_focus
        .iter()
        .find(|(_, handle)| snapshot.focus_ring.shows(handle))
        .map(|(selection, _)| *selection);
    let groups = theme_card_groups(
        &snapshot.settings,
        &snapshot.custom_themes,
        &snapshot.theme_editor,
        &snapshot.theme_card_bodies,
        cx,
    );
    #[cfg(any(test, feature = "test-support"))]
    {
        let mut recorded = Vec::new();
        for (_, _, cards) in &groups {
            for card in cards {
                let selector = match card.selection {
                    ThemeSelection::BuiltIn(choice) => {
                        format!("settings-theme-{}", choice as usize)
                    }
                    ThemeSelection::Custom(id) => format!("settings-custom-theme-{id}"),
                    ThemeSelection::Omarchy => "settings-theme-omarchy".into(),
                };
                let accessible_name = card
                    .accessible_name
                    .clone()
                    .unwrap_or_else(|| format!("{} theme", card.name).into());
                recorded.push((selector, accessible_name.to_string()));
            }
        }
        host.record_card_names(recorded, cx);
    }
    div()
        .debug_selector(|| "settings-theme-picker".into())
        .flex()
        .flex_col()
        .gap_4()
        .children(
            groups
                .into_iter()
                .filter(|(_, _, cards)| !cards.is_empty())
                .map(|(key, title, cards)| {
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .debug_selector(|| format!("settings-theme-group-{key}"))
                                .text_size(appearance::ui_text(12.))
                                .text_color(rgb(p.muted))
                                .font_weight(FontWeight::MEDIUM)
                                .child(title),
                        )
                        .children(cards.chunks(columns).map(|row| {
                            let focus = row
                                .iter()
                                .map(|card| {
                                    Some(
                                        theme_card_focus(
                                            &snapshot.theme_card_focus,
                                            card.selection,
                                        )
                                        .clone(),
                                    )
                                })
                                .collect();
                            div()
                                .on_children_prepainted(keep_in_view(
                                    &snapshot.theme_editor,
                                    focus,
                                    cx,
                                ))
                                .flex()
                                .gap_3()
                                .children(row.iter().map(|card| {
                                    let button = theme_card(
                                        host,
                                        snapshot,
                                        card,
                                        selected == Some(card.selection),
                                        p,
                                    );
                                    if focused == Some(card.selection) {
                                        focused_theme_card(button, p.accent)
                                    } else {
                                        button.into_any_element()
                                    }
                                }))
                                .children(
                                    (row.len()..columns)
                                        .map(|_| div().flex_1().min_w_0().p(px(2.)).border_1()),
                                )
                        }))
                        .when(key == "desktop", |group| {
                            group.children(desktop_theme_reason(p, cx))
                        })
                }),
        )
        .into_any_element()
}

pub fn render_settings(
    host: &Rc<dyn SettingsHost>,
    snapshot: &SettingsRenderSnapshot,
    width: Pixels,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    snapshot.theme_editor.page().reveal(window, cx);
    let p = palette(cx);
    let page = snapshot.theme_editor.page();
    let busy = snapshot.busy;
    let looks_busy = snapshot.looks_busy;
    let compact = width < appearance::ui_size(1060.);
    let narrow = width < appearance::ui_size(720.);
    let retry = page.focus("retry-save-settings", cx);
    let theme_columns = if narrow {
        2
    } else if compact {
        3
    } else {
        4
    };
    let branch_edited = snapshot.branch_input.read(cx).value().as_ref()
        != snapshot.settings.default_branch.as_str();
    let loaded = snapshot.loaded_identity.as_ref();
    let (name, email) = (
        snapshot.identity_name_input.read(cx).value(),
        snapshot.identity_email_input.read(cx).value(),
    );
    let identity_edited =
        loaded.is_some_and(|profile| name.trim() != profile.name || email.trim() != profile.email);
    let desktop_theme = follows_desktop_theme(&snapshot.settings, cx);
    let follow_checked = snapshot.settings.follow_system && !desktop_theme;
    let follow = page.focus("follow-system", cx);
    let follow_description: SharedString = if desktop_theme {
        "Omarchy follows your desktop theme".into()
    } else {
        "Braden in Light Mode; your selected dark palette in Dark Mode.".into()
    };
    #[cfg(any(test, feature = "test-support"))]
    host.record_follow_system_row(
        (follow_checked, desktop_theme, follow_description.clone()),
        cx,
    );
    let density_focus: Vec<_> = (0..Density::ALL.len())
        .map(|index| page.focus(("settings-density", index), cx))
        .collect();
    let (density_row_in_view, density_segments_drawn) =
        keep_row_in_view(&snapshot.theme_editor, &density_focus, cx);
    let density_segments = div()
        .debug_selector(|| "settings-density-segments".into())
        .on_children_prepainted(density_segments_drawn)
        .flex()
        .gap_1()
        .p_1()
        .rounded(px(8.))
        .bg(rgb(p.canvas))
        .children(
            Density::ALL
                .into_iter()
                .enumerate()
                .map(|(index, density)| {
                    let selected = snapshot.settings.density == density;
                    let h_density = Rc::clone(host);
                    Button::new(("settings-density", index))
                        .track_focus(&density_focus[index])
                        .small()
                        .with_variant(appearance::control_button_variant(selected))
                        .label(density.label())
                        .selected(selected)
                        .toggled(selected)
                        .debug_selector(move || format!("settings-density-{index}"))
                        .when(selected, |button| {
                            button.hover(appearance::control_selected_hover)
                        })
                        .on_click(move |_, window, cx| {
                            h_density.set_density(density, window, cx);
                        })
                }),
        );
    let h_follow = Rc::clone(host);
    let appearance = div()
        .flex()
        .flex_col()
        .gap_5()
        .child(
            div()
                .on_children_prepainted(keep_in_view(
                    &snapshot.theme_editor,
                    vec![Some(follow.clone())],
                    cx,
                ))
                .debug_selector(|| "follow-system-switch".into())
                .child(
                    switch_row(
                        "follow-system",
                        FOLLOW_SYSTEM,
                        FOLLOW_SYSTEM,
                        follow_description,
                        &[],
                        cx,
                    )
                    .track_focus(&follow)
                    .checked(follow_checked)
                    .disabled(desktop_theme)
                    .on_click(move |checked, window, cx| {
                        h_follow.set_follow_system(*checked, window, cx);
                    }),
                ),
        )
        .when(
            {
                #[cfg(target_os = "macos")]
                {
                    true
                }
                #[cfg(target_os = "linux")]
                {
                    appearance::has_linux_portal_accent(cx)
                }
                #[cfg(not(any(target_os = "macos", target_os = "linux")))]
                {
                    false
                }
            },
            |col| {
                let accent_focus = page.focus("use-system-accent", cx);
                let (title, detail) = if cfg!(target_os = "macos") {
                    (
                        "Use macOS accent color",
                        "Match your macOS System Settings accent color, fitted to GitTurtle's readability rules.",
                    )
                } else {
                    (
                        "Use desktop accent color",
                        "Match your desktop accent color, fitted to GitTurtle's readability rules.",
                    )
                };
                let h_accent = Rc::clone(host);
                col.child(
                    div()
                        .on_children_prepainted(keep_in_view(
                            &snapshot.theme_editor,
                            vec![Some(accent_focus.clone())],
                            cx,
                        ))
                        .debug_selector(|| "use-system-accent-switch".into())
                        .child(
                            switch_row(
                                "use-system-accent",
                                title,
                                title,
                                detail,
                                &[],
                                cx,
                            )
                            .track_focus(&accent_focus)
                            .checked(snapshot.settings.system_accent)
                            .on_click(move |checked: &bool, window, cx| {
                                h_accent.set_system_accent(*checked, window, cx);
                            }),
                        ),
                )
            },
        )
        .child(render_theme_picker(host, snapshot, theme_columns, cx))
        .child(theme_editor::YourThemesCard::new(host.theme_editor_host()).into_any_element())
        .child(render_text_size_setting(host, snapshot, false, cx))
        .child(render_text_size_setting(host, snapshot, true, cx))
        .children(render_code_font_setting(host, snapshot, cx))
        .child(
            div().on_children_prepainted(density_row_in_view).child(
                div()
                    .debug_selector(|| "settings-density-row".into())
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .when(narrow, |row| row.flex_col())
                    .pt_4()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .child(setting_description(
                        "List density",
                        "A little breathing room, or more at a glance.",
                        cx,
                    ))
                    .child(if narrow {
                        density_segments.into_any_element()
                    } else {
                        on_title_line(density_segments, rem(), cx).into_any_element()
                    }),
            ),
        )
        .child(render_display_setting(
            host,
            snapshot,
            DisplaySetting::ReduceMotion,
            narrow,
            cx,
        ))
        .child(render_display_setting(
            host,
            snapshot,
            DisplaySetting::IncreaseContrast,
            narrow,
            cx,
        ))
        .into_any_element();

    let save_editor = page.focus("save-external-editor", cx);
    let macos_terminals = snapshot.macos_terminals;
    let presets_focus =
        (!macos_terminals.is_empty()).then(|| page.focus("macos-terminal-presets", cx));
    let save_terminal = page.focus("save-external-terminal", cx);
    let mut terminal_focus = vec![Some(snapshot.terminal_input.focus_handle(cx))];
    if let Some(focus) = &presets_focus {
        terminal_focus.push(Some(focus.clone()));
    }
    terminal_focus.push(Some(save_terminal.clone()));
    let reopen_last = page.focus("settings-reopen-last", cx);
    let project_pane = page.focus("settings-project-pane", cx);
    let save_branch = page.focus("save-default-branch", cx);
    let h_editor = Rc::clone(host);
    let h_terminal = Rc::clone(host);
    let h_reopen = Rc::clone(host);
    let h_pane = Rc::clone(host);
    let h_branch = Rc::clone(host);
    let startup = div()
        .flex()
        .flex_col()
        .gap_5()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(setting_description(
                    "External editor",
                    if cfg!(target_os = "macos") {
                        "Application name, such as Visual Studio Code. File → Open Repository in Editor opens the current folder."
                    } else {
                        "Executable name or path, such as code. Menu → Open repository in editor opens the current folder; left empty on Omarchy, your Omarchy editor opens it."
                    },
                    cx,
                ))
                .child(
                    div()
                        .on_children_prepainted(keep_in_view(
                            &snapshot.theme_editor,
                            vec![
                                Some(snapshot.editor_input.focus_handle(cx)),
                                Some(save_editor.clone()),
                            ],
                            cx,
                        ))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .debug_selector(|| "settings-editor-field".into())
                                .flex_1()
                                .min_w_0()
                                .child(
                                    Input::new(&snapshot.editor_input)
                                        .aria_label("External editor"),
                                ),
                        )
                        .child(
                            Button::new("save-external-editor")
                                .track_focus(&save_editor)
                                .debug_selector(|| "save-external-editor".into())
                                .label("Save editor")
                                .disabled(
                                    snapshot.editor_input.read(cx).value().trim()
                                        == snapshot.settings.external_editor,
                                )
                                .tooltip("Save the editor that opens repositories")
                                .on_click(move |_, window, cx| {
                                    h_editor.save_external_editor(window, cx);
                                }),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(setting_description(
                    "External terminal",
                    if cfg!(target_os = "macos") {
                        "Optional application name, such as Ghostty or iTerm. Leave empty to use Terminal."
                    } else {
                        "Optional executable name or path, such as ghostty or kitty. Leave empty to use xdg-terminal-exec or $TERMINAL."
                    },
                    cx,
                ))
                .child(
                    div()
                        .on_children_prepainted(keep_in_view(
                            &snapshot.theme_editor,
                            terminal_focus,
                            cx,
                        ))
                        .flex()
                        .when(narrow && !macos_terminals.is_empty(), |row| {
                            row.flex_wrap().justify_end()
                        })
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .debug_selector(|| "settings-terminal-field".into())
                                .flex_1()
                                .min_w(if narrow && !macos_terminals.is_empty() {
                                    appearance::ui_size(180.)
                                } else {
                                    px(0.)
                                })
                                .child(
                                    Input::new(&snapshot.terminal_input)
                                        .aria_label("External terminal"),
                                ),
                        )
                        .when_some(presets_focus.as_ref(), |row, presets_focus| {
                            let h_preset = Rc::clone(host);
                            let current_term = snapshot.settings.external_terminal.clone();
                            row.child(
                                Button::new("macos-terminal-presets")
                                    .track_focus(presets_focus)
                                    .debug_selector(|| "macos-terminal-presets".into())
                                    .label("Installed…")
                                    .dropdown_caret(true)
                                    .accessibility_label("Installed macOS terminals")
                                    .tooltip("Choose an installed macOS terminal application")
                                    .app_menu(move |mut menu, _, _| {
                                        for &(label, value) in macos_terminals {
                                            let checked = current_term.eq_ignore_ascii_case(value)
                                                || (value.eq_ignore_ascii_case("iTerm")
                                                    && current_term.eq_ignore_ascii_case("iTerm2"))
                                                || (value.eq_ignore_ascii_case("Terminal")
                                                    && current_term.trim().is_empty());
                                            let h_item = Rc::clone(&h_preset);
                                            menu = menu.item(
                                                PopupMenuItem::new(label)
                                                    .checked(checked)
                                                    .on_click(move |_, window, cx| {
                                                        h_item.select_external_terminal_preset(
                                                            value, window, cx,
                                                        );
                                                    }),
                                            );
                                        }
                                        menu
                                    }),
                            )
                        })
                        .child(
                            Button::new("save-external-terminal")
                                .track_focus(&save_terminal)
                                .debug_selector(|| "save-external-terminal".into())
                                .label("Save terminal")
                                .disabled(
                                    snapshot.terminal_input.read(cx).value().trim()
                                        == snapshot.settings.external_terminal,
                                )
                                .tooltip(
                                    "Save the terminal that opens repositories and terminal editors",
                                )
                                .on_click(move |_, window, cx| {
                                    h_terminal.save_external_terminal(window, cx);
                                }),
                        ),
                ),
        )
        .child(
            div()
                .on_children_prepainted(keep_in_view(
                    &snapshot.theme_editor,
                    vec![Some(reopen_last.clone())],
                    cx,
                ))
                .debug_selector(|| "settings-reopen-last-row".into())
                .child(
                    switch_row(
                        "settings-reopen-last",
                        REOPEN_LAST,
                        REOPEN_LAST,
                        "Reopen the selected tab and retain up to eight saved repository tabs.",
                        &[],
                        cx,
                    )
                    .track_focus(&reopen_last)
                    .checked(snapshot.settings.reopen_last)
                    .on_click(move |checked: &bool, window, cx| {
                        h_reopen.set_reopen_last(*checked, window, cx);
                    }),
                ),
        )
        .child({
            let shown: SharedString = PROJECT_PANE_DESCRIPTION.into();
            let held: SharedString = snapshot.project_pane_held_back_description.into();
            let held_back = snapshot.project_pane_held_back;
            div()
                .on_children_prepainted(keep_in_view(
                    &snapshot.theme_editor,
                    vec![Some(project_pane.clone())],
                    cx,
                ))
                .debug_selector(|| "settings-project-pane-row".into())
                .child(
                    switch_row(
                        "settings-project-pane",
                        PROJECT_PANE,
                        PROJECT_PANE,
                        if held_back {
                            held.clone()
                        } else {
                            shown.clone()
                        },
                        &[shown, held],
                        cx,
                    )
                    .track_focus(&project_pane)
                    .checked(snapshot.settings.project_pane)
                    .on_click(move |checked: &bool, window, cx| {
                        h_pane.switch_project_pane(*checked, window, cx);
                    }),
                )
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(field_description(
                    "Default branch",
                    "Used when creating a new repository.",
                    cx,
                ))
                .child(
                    div()
                        .on_children_prepainted(keep_in_view(
                            &snapshot.theme_editor,
                            vec![
                                Some(snapshot.branch_input.focus_handle(cx)),
                                Some(save_branch.clone()),
                            ],
                            cx,
                        ))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    Input::new(&snapshot.branch_input)
                                        .aria_label("Default branch"),
                                ),
                        )
                        .child(
                            Button::new("save-default-branch")
                                .track_focus(&save_branch)
                                .debug_selector(|| "save-default-branch".into())
                                .label("Save")
                                .disabled(!branch_edited)
                                .tooltip("Save the default branch for new repositories")
                                .on_click(move |_, window, cx| {
                                    h_branch.save_default_branch(window, cx);
                                }),
                        ),
                ),
        )
        .into_any_element();

    let save_identity = page.focus("save-repository-identity", cx);
    let reset_identity = page.focus("use-current-identity", cx);
    let marked = snapshot.marked;
    let identity = if let Some((repo_path, repository_name)) = &snapshot.repository {
        let repo_path_display = repo_path.display().to_string();
        let repository_identity = format!("{repository_name}\n{repo_path_display}");
        let manage_profiles = page.focus("settings-manage-profiles", cx);
        let pull = ghost_pull(window);
        let line: SharedString = match loaded {
            _ if marked => format!(
                "{} · {}",
                snapshot.unavailable_reason, snapshot.unavailable_way_back
            )
            .into(),
            Some(profile) if !profile.name.is_empty() && !profile.email.is_empty() => {
                format!("Current identity: {} <{}>", profile.name, profile.email).into()
            }
            Some(_) => "A commit identity has not been configured yet.".into(),
            None => "Git identity has not been loaded yet.".into(),
        };
        let noted = !marked && loaded.is_some();
        let refusal = if marked {
            Some(snapshot.unavailable_reason)
        } else {
            snapshot.identity_wait
        };
        let mut kept = vec![
            None,
            Some(snapshot.identity_name_input.focus_handle(cx)),
            Some(snapshot.identity_email_input.focus_handle(cx)),
        ];
        kept.extend((!marked).then_some(None));
        kept.push(None);
        kept.extend(noted.then_some(None));
        kept.push(Some(manage_profiles.clone()));
        let h_save_id = Rc::clone(host);
        let h_reset_id = Rc::clone(host);
        let h_profiles = Rc::clone(host);
        div()
            .on_children_prepainted(keep_in_view(&snapshot.theme_editor, kept, cx))
            .flex()
            .flex_col()
            .gap_4()
            .child(
                native_accessibility::static_text(
                    div()
                        .id("settings-repository-identity")
                        .debug_selector(|| "settings-repository-identity".into()),
                    format!("Repository {repository_identity}"),
                )
                .tooltip(move |window, cx| {
                    Tooltip::new(repository_identity.clone()).build(window, cx)
                })
                .rounded(px(8.))
                .bg(rgb(p.canvas))
                .p_3()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon("folder", 14., p.accent))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(appearance::ui_text(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(repository_name.clone()),
                        ),
                )
                .child(
                    div()
                        .text_size(appearance::ui_text(11.))
                        .text_color(rgb(p.muted))
                        .overflow_hidden()
                        .child(repo_path_display),
                )
                .child(
                    div()
                        .debug_selector({
                            let line = line.clone();
                            move || format!("settings-identity-line: {line}")
                        })
                        .text_size(appearance::ui_text(11.))
                        .line_height(relative(1.5))
                        .text_color(rgb(p.muted))
                        .child(line.clone()),
                ),
            )
            .child(settings_field(
                "Name",
                &snapshot.identity_name_input,
                (busy || marked, looks_busy || marked),
                marked.then(|| line.clone()),
                cx,
            ))
            .child(settings_field(
                "Email",
                &snapshot.identity_email_input,
                (busy || marked, looks_busy || marked),
                marked.then(|| line.clone()),
                cx,
            ))
            .when(!marked, |card| {
                let signing = match loaded {
                    Some(profile) if profile.signing => {
                        "Commit signing is enabled in Git. GitTurtle uses your configured signer."
                    }
                    Some(_) => {
                        "Commit signing is off in Git. Your existing Git signing configuration is preserved."
                    }
                    None => "Signing follows your existing Git configuration.",
                };
                card.child(
                    div()
                        .debug_selector(move || format!("settings-signing-line: {signing}"))
                        .text_size(appearance::ui_text(11.))
                        .line_height(relative(1.5))
                        .text_color(rgb(p.muted))
                        .child(signing),
                )
            })
            .child(
                div()
                    .on_children_prepainted(keep_in_view(
                        &snapshot.theme_editor,
                        vec![Some(save_identity.clone()), Some(reset_identity.clone())],
                        cx,
                    ))
                    .flex()
                    .flex_wrap()
                    .gap_y(window.rem_size() * 0.5)
                    .gap_x(window.rem_size() * 0.5 + pull)
                    .child(
                        Button::new("save-repository-identity")
                            .track_focus(&save_identity)
                            .debug_selector(|| "save-repository-identity".into())
                            .primary()
                            .icon(Icon::default().path("icons/check.svg").size(px(14.)))
                            .label(if looks_busy {
                                "Working…"
                            } else {
                                "Save repository identity"
                            })
                            .map(|save| {
                                let unavailable = !identity_edited || marked;
                                let save = refusing(
                                    save,
                                    || "save-repository-identity".into(),
                                    busy || unavailable,
                                    looks_busy || unavailable,
                                );
                                says_why(
                                    save,
                                    "save-repository-identity",
                                    "Save repository identity",
                                    None,
                                    refusal,
                                )
                            })
                            .on_click(move |_, window, cx| {
                                h_save_id.save_identity(window, cx);
                            })
                            .node_recorded(),
                    )
                    .child(
                        button("use-current-identity", "Reset edits", "refresh", false)
                            .track_focus(&reset_identity)
                            .debug_selector(|| "use-current-identity".into())
                            .ml(-pull)
                            .map(|reset| {
                                let unavailable = !identity_edited || marked;
                                let reset = refusing(
                                    reset,
                                    || "use-current-identity".into(),
                                    busy || unavailable,
                                    looks_busy || unavailable,
                                );
                                says_why(
                                    reset,
                                    "use-current-identity",
                                    "Reset edits",
                                    Some("Restore the repository’s current name and email"),
                                    refusal,
                                )
                            })
                            .on_click(move |_, window, cx| {
                                h_reset_id.reset_identity_edits(window, cx);
                            })
                            .node_recorded(),
                    ),
            )
            .when(noted, |card| {
                let note = if loaded.is_some_and(|profile| profile.private_worktree) {
                    "Name and email are saved only to this worktree’s existing private Git configuration."
                } else {
                    "Name and email are saved to repository Git configuration shared by linked worktrees. Global identity is preserved."
                };
                card.child(
                    div()
                        .debug_selector(move || format!("settings-identity-note: {note}"))
                        .text_size(appearance::ui_text(11.))
                        .line_height(relative(1.5))
                        .text_color(rgb(p.muted))
                        .child(note),
                )
            })
            .child(
                button(
                    "settings-manage-profiles",
                    "Manage named profiles…",
                    "user",
                    false,
                )
                .track_focus(&manage_profiles)
                .debug_selector(|| "settings-manage-profiles".into())
                .self_start()
                .ml(-pull)
                .map(|manage| {
                    let manage = refusing(
                        manage,
                        || "settings-manage-profiles".into(),
                        busy || marked,
                        looks_busy || marked,
                    );
                    says_why(
                        manage,
                        "settings-manage-profiles",
                        "Manage named profiles…",
                        None,
                        marked.then_some(snapshot.unavailable_reason),
                    )
                })
                .on_click(move |_, window, cx| {
                    h_profiles.open_profiles(window, cx);
                })
                .node_recorded(),
            )
            .into_any_element()
    } else {
        let open_projects = page.focus("settings-open-projects", cx);
        let h_projects = Rc::clone(host);
        div()
            .on_children_prepainted(keep_in_view(
                &snapshot.theme_editor,
                vec![None, None, None, Some(open_projects.clone())],
                cx,
            ))
            .flex()
            .flex_col()
            .items_start()
            .gap_3()
            .child(icon("commit", 28., p.muted))
            .child(
                div()
                    .text_size(appearance::ui_text(13.))
                    .child("Open a project to set its Git identity."),
            )
            .child(
                div()
                    .text_size(appearance::ui_text(12.))
                    .line_height(relative(1.5))
                    .text_color(rgb(p.muted))
                    .child("Your Git name, email, and signing preference will appear here."),
            )
            .child(
                button(
                    "settings-open-projects",
                    "Choose a project",
                    "folder",
                    false,
                )
                .track_focus(&open_projects)
                .debug_selector(|| "settings-open-projects".into())
                .ml(-ghost_pull(window))
                .on_click(move |_, window, cx| {
                    h_projects.show_projects(window, cx);
                }),
            )
            .into_any_element()
    };

    let h_enter = Rc::clone(host);
    let h_next = Rc::clone(host);
    let h_prev = Rc::clone(host);
    let h_retry = Rc::clone(host);
    div()
        .size_full()
        .key_context(theme_editor::SETTINGS_CONTEXT)
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            h_enter.field_enter(event, window, cx);
        })
        .on_action(move |_: &theme_editor::NextThemeAction, window, cx| {
            if !h_next.tab_theme_rows(true, window, cx) {
                cx.propagate();
            }
        })
        .on_action(move |_: &theme_editor::PreviousThemeAction, window, cx| {
            if !h_prev.tab_theme_rows(false, window, cx) {
                cx.propagate();
            }
        })
        .flex()
        .flex_col()
        .bg(rgb(p.canvas))
        .text_color(rgb(p.text))
        .child(
            native_accessibility::clips_children(
                div()
                    .on_children_prepainted(snapshot.theme_editor.page().observe())
                    .id("settings-scroll")
                    .debug_selector(|| "settings-scroll".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(snapshot.theme_editor.page_scroll())
                    .p_6()
                    .when(narrow, |body| body.p_4())
                    .child(
                        div()
                            .w_full()
                            .max_w(px(1160.))
                            .mx_auto()
                            .flex()
                            .flex_col()
                            .gap_5()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_size(appearance::ui_text(12.))
                                    .text_color(rgb(p.muted))
                                    .child(icon("check", 14., p.accent))
                                    .child("Appearance and layout save automatically."),
                            )
                            .when_some(snapshot.operation_error.as_ref(), |element, error| {
                                let h_retry = Rc::clone(&h_retry);
                                element.child(
                                    div()
                                        .on_children_prepainted(keep_in_view(
                                            &snapshot.theme_editor,
                                            vec![None, Some(retry.clone())],
                                            cx,
                                        ))
                                        .p_3()
                                        .rounded(px(8.))
                                        .bg(rgb(p.removed_background))
                                        .text_color(rgb(p.removed))
                                        .text_size(appearance::ui_text(12.))
                                        .flex()
                                        .items_center()
                                        .gap_3()
                                        .child(div().flex_1().min_w_0().child(error.clone()))
                                        .when(
                                            error.starts_with("Could not save settings:"),
                                            |notice| {
                                                notice.child(
                                                    Button::new("retry-save-settings")
                                                        .track_focus(&retry)
                                                        .label("Retry save")
                                                        .on_click(move |_, window, cx| {
                                                            h_retry.save_preferences(window, cx);
                                                        }),
                                                )
                                            },
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_start()
                                    .gap_5()
                                    .when(compact, |columns| columns.flex_col())
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .when(compact, |column| column.flex_none().w_full())
                                            .flex()
                                            .flex_col()
                                            .gap_5()
                                            .child(settings_section(
                                                "Appearance",
                                                "sliders",
                                                "Choose a palette for your workspace and code previews.",
                                                appearance,
                                                cx,
                                            ))
                                            .child(settings_section(
                                                "History columns",
                                                "columns",
                                                "Keep the information you care about in view.",
                                                render_columns_controls(
                                                    host,
                                                    &snapshot.settings,
                                                    &snapshot.theme_editor,
                                                    true,
                                                    cx,
                                                ),
                                                cx,
                                            ))
                                            .child(settings_section(
                                                "Code & diff",
                                                "diff",
                                                "Choose code typography, indentation, line wrap, and diff matching.",
                                                render_code_diff_controls(host, snapshot, cx),
                                                cx,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .w(px(360.))
                                            .when(compact, |column| column.w_full())
                                            .flex_shrink_0()
                                            .flex()
                                            .flex_col()
                                            .gap_5()
                                            .child(settings_section(
                                                "Projects",
                                                "folder",
                                                "Choose how new sessions and projects start.",
                                                startup,
                                                cx,
                                            ))
                                            .child(settings_section(
                                                "Git identity",
                                                "user",
                                                "The name behind your commits.",
                                                identity,
                                                cx,
                                            ))
                                            .child(settings_section(
                                                "Custom commands",
                                                "terminal",
                                                "Explicit local tools invoked directly without a shell.",
                                                render_custom_commands_controls(host, snapshot, cx),
                                                cx,
                                            ))
                                            .child(settings_section(
                                                "Updates",
                                                "refresh",
                                                "Signed release checks and optional install on quit.",
                                                render_updates_controls(host, snapshot, cx),
                                                cx,
                                            )),
                                    ),
                            ),
                    ),
            ),
        )
        .into_any_element()
}
