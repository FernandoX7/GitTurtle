use super::*;
use crate::settings_widgets::{
    SWITCHES, beside_title, page_shows, rem, segment_built, shown, switch_built, title_line,
};
#[cfg(target_os = "linux")]
use gitturtle_ui::appearance::PaletteExt as _;
use gitturtle_ui::{
    a11y::written,
    appearance::{ResolvedThemeExt as _, ThemeChoiceExt as _},
    test_support::draw,
};

struct Reachable {
    label: Option<String>,
    bounds: Option<gpui::accesskit::Rect>,
    clip: Option<gpui::accesskit::Rect>,
}

fn reachable(update: gpui::accesskit::TreeUpdate) -> Vec<Reachable> {
    use accesskit_consumer::{Node, Tree, common_filter};
    fn walk(node: Node<'_>, clip: Option<gpui::accesskit::Rect>, found: &mut Vec<Reachable>) {
        found.push(Reachable {
            label: node.label(),
            bounds: node.bounding_box(),
            clip,
        });
        let clip = if node.clips_children() {
            node.bounding_box()
        } else {
            clip
        };
        for child in node.filtered_children(common_filter) {
            walk(child, clip, found);
        }
    }
    let tree = Tree::new(update, true);
    let mut found = Vec::new();
    walk(tree.state().root(), None, &mut found);
    found
}
use gpui_kit::component::Root;
use std::cell::RefCell;

fn init_test_env(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gitturtle_ui::desktop_text::register_bundled_fonts(cx);
        gpui_kit::init(cx);
        theme_editor::init(cx);
        crate::shortcuts::bind_keys(cx);
    });
}

struct TestSettingsHost {
    custom_themes: Vec<CustomTheme>,
    settings: AppSettings,
    picker_cards: CardSlots,
    theme_previews: ThemePreviewList,
    theme_card_bodies: ThemeCardBodyList,
    theme_card_focus: ThemeCardFocusList,
    theme_cards_ready: bool,
    theme_editor: theme_editor::State,
    focus_ring: FocusRing,
    app_focus: FocusHandle,
    header_focus: FocusHandle,
    settings_ui: Option<SettingsUi>,
    card_names: Rc<RefCell<Vec<(String, String)>>>,
    follow_system_row: Rc<RefCell<Option<(bool, bool, SharedString)>>>,
    #[cfg(target_os = "linux")]
    omarchy_revision: Option<u64>,
    _subscriptions: Vec<Subscription>,
}

impl TestSettingsHost {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let app_focus = cx.focus_handle();
        let header_focus = cx.focus_handle();
        let mut subscriptions = Vec::new();
        subscriptions.push(cx.observe_in(&cx.entity(), window, |this, _, window, cx| {
            this.ensure_ui(window, cx);
            this.ensure_cards(cx);
            this.sync_cards(cx);
            let ui = this.settings_ui.as_ref();
            notify_settings_page(ui, cx);
        }));
        #[cfg(target_os = "linux")]
        {
            subscriptions.push(cx.observe_global_in::<appearance::omarchy::Omarchy>(
                window,
                |this, window, cx| {
                    this.omarchy_changed(window, cx);
                },
            ));
            cx.defer_in(window, |this, window, cx| {
                this.omarchy_changed(window, cx);
            });
            subscriptions.push(
                cx.observe_global_in::<native_accessibility::DesktopDisplay>(
                    window,
                    |this, window, cx| {
                        this.apply_appearance(window, cx);
                        cx.notify();
                    },
                ),
            );
        }
        Self {
            custom_themes: Vec::new(),
            settings: AppSettings::default(),
            picker_cards: CardSlots::default(),
            theme_previews: Vec::new(),
            theme_card_bodies: Vec::new(),
            theme_card_focus: Vec::new(),
            theme_cards_ready: false,
            theme_editor: theme_editor::State::default(),
            focus_ring: FocusRing::default(),
            app_focus,
            header_focus,
            settings_ui: None,
            card_names: Rc::new(RefCell::new(Vec::new())),
            follow_system_row: Rc::new(RefCell::new(None)),
            #[cfg(target_os = "linux")]
            omarchy_revision: None,
            _subscriptions: subscriptions,
        }
    }

    fn ensure_cards(&mut self, cx: &mut App) {
        ensure_theme_cards(
            ThemeCardStore {
                ready: &mut self.theme_cards_ready,
                custom_themes: &mut self.custom_themes,
                previews: &mut self.theme_previews,
                bodies: &mut self.theme_card_bodies,
                focus: &mut self.theme_card_focus,
            },
            cx,
        );
    }

    fn sync_cards(&self, cx: &mut App) {
        sync_theme_cards(
            self.theme_cards_ready,
            &self.settings,
            &self.custom_themes,
            &self.theme_editor,
            &self.theme_card_bodies,
            cx,
        );
    }

    fn ensure_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) -> &SettingsUi {
        if self.settings_ui.is_none() {
            let host: Rc<dyn SettingsHost> = Rc::new(HostHandle(cx.entity().downgrade()));
            let ui = SettingsUi::new(host, &self.settings, window, cx);
            self.settings_ui = Some(ui);
        }
        self.settings_ui.as_ref().expect("settings_ui initialized")
    }

    fn effective_theme(&self, cx: &App) -> appearance::custom::ResolvedTheme {
        if let Some(preview) = self.theme_editor.preview() {
            return appearance::custom::ResolvedTheme {
                selection: self.settings.theme,
                palette: preview,
                is_light: preview.is_light(),
            };
        }
        let system_is_dark = matches!(
            cx.window_appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        self.settings
            .resolved_theme(!system_is_dark, &self.custom_themes)
    }

    fn apply_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let resolved = self.effective_theme(cx);
        resolved.apply(Some(window), cx);
        appearance::apply_text_sizes(
            self.settings.interface_text_size,
            self.settings.code_text_size,
            window,
            cx,
        );
        notify_settings_page(self.settings_ui.as_ref(), cx);
        cx.notify();
    }

    fn set_custom_themes(&mut self, themes: Vec<CustomTheme>, cx: &mut Context<Self>) {
        let ui_page = self.settings_ui.as_ref().map(|ui| ui.page.clone());
        set_custom_themes(
            ThemeCardStore {
                ready: &mut self.theme_cards_ready,
                custom_themes: &mut self.custom_themes,
                previews: &mut self.theme_previews,
                bodies: &mut self.theme_card_bodies,
                focus: &mut self.theme_card_focus,
            },
            themes,
            self.settings_ui.as_ref(),
            cx,
        );
        if let Some(page) = ui_page {
            App::notify(cx, page.entity_id());
        }
        cx.notify();
    }

    fn choose_theme(&mut self, theme: ThemeSelection, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.theme == theme && !self.settings.follow_system {
            return;
        }
        self.settings.theme = theme;
        self.settings.follow_system = false;
        self.apply_appearance(window, cx);
    }

    #[cfg(target_os = "linux")]
    fn omarchy_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(revision) = appearance::omarchy::card(cx).map(|card| card.revision) else {
            return;
        };
        if self.omarchy_revision == Some(revision) {
            return;
        }
        self.omarchy_revision = Some(revision);
        let synced = sync_omarchy_card(
            ThemeCardStore {
                ready: &mut self.theme_cards_ready,
                custom_themes: &mut self.custom_themes,
                previews: &mut self.theme_previews,
                bodies: &mut self.theme_card_bodies,
                focus: &mut self.theme_card_focus,
            },
            cx,
        );
        if synced.is_some()
            && self.settings.theme == ThemeSelection::Omarchy
            && self.theme_editor.preview().is_none()
            && self.effective_theme(cx).palette.as_applied(cx) != palette(cx)
        {
            self.apply_appearance(window, cx);
        } else {
            notify_settings_page(self.settings_ui.as_ref(), cx);
            cx.notify();
        }
    }

    fn notify_settings_page(&self, cx: &mut App) {
        notify_settings_page(self.settings_ui.as_ref(), cx);
    }

    fn page_focus(&self, id: impl Into<ElementId>, cx: &mut App) -> FocusHandle {
        self.theme_editor.page().focus(id, cx)
    }

    #[cfg(target_os = "linux")]
    fn theme_card_body(&self, selection: ThemeSelection) -> &Entity<ThemeCardBody> {
        theme_card_body(&self.theme_card_bodies, selection)
    }

    fn theme_preview_body(&self, selection: ThemeSelection) -> &Entity<ThemePreviewBody> {
        theme_preview_body(&self.theme_previews, selection)
    }

    fn theme_card_focus(&self, selection: ThemeSelection) -> &FocusHandle {
        theme_card_focus(&self.theme_card_focus, selection)
    }

    fn selected_theme_card(&self, cx: &App) -> Option<ThemeSelection> {
        selected_theme_card(&self.settings, &self.custom_themes, cx)
    }

    fn follows_desktop_theme(&self, cx: &App) -> bool {
        follows_desktop_theme(&self.settings, cx)
    }
}

impl Render for TestSettingsHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.focus_ring.begin_frame(window, cx);
        self.ensure_cards(cx);
        self.ensure_ui(window, cx);
        let ui = self.settings_ui.as_ref().expect("settings_ui initialized");
        let page = settings_page_element(ui, &self.picker_cards, window);
        div()
            .id("gitturtle-page")
            .track_focus(&self.app_focus)
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex().items_center().px_2().py_1().child(
                button("test-header-btn", "Header", "", false).track_focus(&self.header_focus),
            ))
            .child(div().flex_1().min_h_0().child(page))
            .child(self.focus_ring.pointer_listener())
    }
}

#[derive(Clone)]
struct HostHandle(WeakEntity<TestSettingsHost>);

impl SettingsHost for HostHandle {
    fn prepare_render(&self, _: &Window, cx: &mut App) -> Option<SettingsRenderSnapshot> {
        self.0
            .update(cx, |host, cx| {
                host.picker_cards.0.borrow_mut().clear();
                host.ensure_cards(cx);
                host.sync_cards(cx);
                let ui = host.settings_ui.as_ref()?;
                Some(SettingsRenderSnapshot {
                    settings: host.settings.clone(),
                    custom_themes: host.custom_themes.clone(),
                    picker_cards: host.picker_cards.clone(),
                    theme_previews: host.theme_previews.clone(),
                    theme_card_bodies: host.theme_card_bodies.clone(),
                    theme_card_focus: host.theme_card_focus.clone(),
                    focus_ring: host.focus_ring.clone(),
                    theme_editor: host.theme_editor.clone(),
                    operation_error: None,
                    busy: false,
                    looks_busy: false,
                    status: String::new(),
                    profile: None,
                    loaded_identity: None,
                    identity_wait: None,
                    repository: None,
                    marked: false,
                    project_pane_held_back: false,
                    project_pane_held_back_description: PROJECT_PANE_DESCRIPTION,
                    unavailable_reason: "Repository unavailable",
                    unavailable_way_back: "Refresh, or choose a repository with Open Repository",
                    macos_terminals: &[],
                    updates: UpdatesSnapshot {
                        version: "0.1.5",
                        build_number: 1,
                        install_label: "Test".into(),
                        ..UpdatesSnapshot::default()
                    },
                    branch_input: ui.branch.clone(),
                    editor_input: ui.editor.clone(),
                    terminal_input: ui.terminal.clone(),
                    identity_name_input: ui.identity_name.clone(),
                    identity_email_input: ui.identity_email.clone(),
                })
            })
            .ok()
            .flatten()
    }

    fn theme_editor_host(&self) -> Rc<dyn ThemeEditorHost> {
        Rc::new(self.clone())
    }

    fn set_density(&self, density: Density, _: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            if host.settings.density != density {
                host.settings.density = density;
                host.notify_settings_page(cx);
                cx.notify();
            }
        });
    }

    fn set_follow_system(&self, checked: bool, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            if host.follows_desktop_theme(cx) {
                return;
            }
            host.settings.follow_system = checked;
            host.apply_appearance(window, cx);
        });
    }

    fn set_system_accent(&self, checked: bool, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            host.settings.system_accent = checked;
            appearance::sync_macos_system_accent(cx);
            host.apply_appearance(window, cx);
        });
    }

    fn set_system_code_font(&self, checked: bool, _: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            if host.settings.system_code_font != checked {
                host.settings.system_code_font = checked;
                #[cfg(target_os = "linux")]
                gitturtle_ui::desktop_text::set_system_code_font(checked, cx);
                host.notify_settings_page(cx);
                cx.notify();
            }
        });
    }

    fn choose_text_size(&self, code: bool, size: u8, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            if code {
                host.settings.code_text_size = size;
            } else {
                host.settings.interface_text_size = size;
            }
            host.settings.normalize();
            host.apply_appearance(window, cx);
        });
    }

    fn choose_display(
        &self,
        setting: DisplaySetting,
        choice: DisplayChoice,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _ = self.0.update(cx, |host, cx| {
            let current = match setting {
                DisplaySetting::ReduceMotion => &mut host.settings.reduce_motion,
                DisplaySetting::IncreaseContrast => &mut host.settings.increase_contrast,
            };
            if *current == choice {
                return;
            }
            *current = choice;
            native_accessibility::set_display_choices(&host.settings, cx);
            native_accessibility::sync_preferences(cx);
            host.apply_appearance(window, cx);
        });
    }

    fn choose_theme(&self, theme: ThemeSelection, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            host.choose_theme(theme, window, cx);
        });
    }

    fn set_code_font(&self, font: String, _: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            host.settings.code_font = font;
            host.notify_settings_page(cx);
            cx.notify();
        });
    }

    fn set_tab_width(&self, width: u8, _: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            host.settings.tab_width = width;
            host.notify_settings_page(cx);
            cx.notify();
        });
    }

    fn set_diff_word_wrap(&self, wrap: bool, _: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            host.settings.diff_word_wrap = wrap;
            host.notify_settings_page(cx);
            cx.notify();
        });
    }

    fn set_diff_algorithm(&self, alg: DiffAlgorithmPref, _: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            host.settings.diff_algorithm = alg;
            host.notify_settings_page(cx);
            cx.notify();
        });
    }

    fn set_graph_spacing(&self, spacing: u8, _: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            host.settings.graph_spacing = spacing;
            host.notify_settings_page(cx);
            cx.notify();
        });
    }

    fn set_column_visible(&self, id: ColumnId, visible: bool, _: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            host.settings.columns.set_visible(id, visible);
            host.notify_settings_page(cx);
            cx.notify();
        });
    }

    fn reset_columns(&self, _: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            host.settings.columns.reset();
            host.notify_settings_page(cx);
            cx.notify();
        });
    }

    fn save_external_editor(&self, _: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            if let Some(ui) = &host.settings_ui {
                host.settings.external_editor = ui.editor.read(cx).value().trim().to_owned();
                host.notify_settings_page(cx);
                cx.notify();
            }
        });
    }

    fn save_external_terminal(&self, _: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            if let Some(ui) = &host.settings_ui {
                host.settings.external_terminal = ui.terminal.read(cx).value().trim().to_owned();
                host.notify_settings_page(cx);
                cx.notify();
            }
        });
    }

    fn select_external_terminal_preset(
        &self,
        value: &'static str,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _ = self.0.update(cx, |host, cx| {
            host.settings.external_terminal = value.to_owned();
            if let Some(ui) = &host.settings_ui {
                ui.terminal
                    .update(cx, |input, cx| input.set_value(value, window, cx));
            }
            host.notify_settings_page(cx);
            cx.notify();
        });
    }

    fn set_reopen_last(&self, checked: bool, _: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            if host.settings.reopen_last != checked {
                host.settings.reopen_last = checked;
                host.notify_settings_page(cx);
                cx.notify();
            }
        });
    }

    fn switch_project_pane(&self, checked: bool, _: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            if host.settings.project_pane != checked {
                host.settings.project_pane = checked;
                host.notify_settings_page(cx);
                cx.notify();
            }
        });
    }

    fn save_default_branch(&self, _: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |host, cx| {
            if let Some(ui) = &host.settings_ui {
                host.settings.default_branch = ui.branch.read(cx).value().to_string();
                host.notify_settings_page(cx);
                cx.notify();
            }
        });
    }

    fn save_identity(&self, _: &mut Window, _: &mut App) {}
    fn reset_identity_edits(&self, _: &mut Window, _: &mut App) {}
    fn open_profiles(&self, _: &mut Window, _: &mut App) {}
    fn show_projects(&self, _: &mut Window, _: &mut App) {}
    fn remove_custom_command(&self, _: &str, _: &mut Window, _: &mut App) {}
    fn save_custom_command(
        &self,
        _: CustomCommand,
        _: &mut Window,
        _: &mut App,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    fn tab_theme_rows(&self, forward: bool, window: &mut Window, cx: &mut App) -> bool {
        let theme_host: Rc<dyn ThemeEditorHost> = Rc::new(self.clone());
        theme_editor::tab_theme_rows(&theme_host, forward, window, cx)
    }

    fn field_enter(&self, _: &KeyDownEvent, _: &mut Window, _: &mut App) {}
    fn save_preferences(&self, _: &mut Window, _: &mut App) {}
    fn check_for_updates(&self, _: &mut Window, _: &mut App) {}
    fn review_update(&self, _: bool, _: &mut Window, _: &mut App) {}
    fn cancel_update(&self, _: &mut App) {}
    fn reset_corrupt_updater_store(&self, _: &mut App) {}
    fn set_auto_check_updates(&self, _: bool, _: &mut App) {}
    fn set_auto_install_on_quit(&self, _: bool, _: &mut App) {}
    fn record_card_names(&self, names: Vec<(String, String)>, cx: &App) {
        let _ = self
            .0
            .read_with(cx, |host, _| *host.card_names.borrow_mut() = names);
    }
    fn record_follow_system_row(&self, row: (bool, bool, SharedString), cx: &App) {
        let _ = self
            .0
            .read_with(cx, |host, _| host.follow_system_row.replace(Some(row)));
    }
}

impl ThemeEditorHost for HostHandle {
    fn custom_themes(&self, cx: &App) -> Vec<CustomTheme> {
        self.0
            .read_with(cx, |app, _| app.custom_themes.clone())
            .unwrap_or_default()
    }

    fn set_custom_themes(&self, themes: Vec<CustomTheme>, cx: &mut App) {
        let _ = self.0.update(cx, |app, cx| {
            app.set_custom_themes(themes, cx);
        });
    }

    fn settings_theme(&self, cx: &App) -> (ThemeSelection, bool) {
        self.0
            .read_with(cx, |app, _| {
                (app.settings.theme, app.settings.follow_system)
            })
            .unwrap_or_default()
    }

    fn set_settings_theme(
        &self,
        theme: ThemeSelection,
        follow_system: bool,
        _: &mut Window,
        cx: &mut App,
    ) {
        let _ = self.0.update(cx, |app, cx| {
            app.settings.theme = theme;
            app.settings.follow_system = follow_system;
            cx.notify();
        });
    }

    fn effective_theme(&self, cx: &App) -> appearance::custom::ResolvedTheme {
        self.0
            .read_with(cx, |app, cx| app.effective_theme(cx))
            .unwrap_or_else(|_| appearance::custom::ResolvedTheme::built_in(ThemeChoice::default()))
    }

    fn focus_ring(&self, cx: &App) -> FocusRing {
        self.0
            .read_with(cx, |app, _| app.focus_ring.clone())
            .unwrap_or_default()
    }

    fn page_focus(&self, id: &'static str, cx: &mut App) -> FocusHandle {
        self.0
            .update(cx, |app, cx| app.page_focus(id, cx))
            .unwrap_or_else(|_| cx.focus_handle())
    }

    fn app_focus(&self, cx: &App) -> FocusHandle {
        self.0
            .read_with(cx, |app, _| app.app_focus.clone())
            .unwrap_or_else(|_| cx.focus_handle())
    }

    fn on_settings_page(&self, _: &App) -> bool {
        true
    }

    fn apply_appearance(&self, window: &mut Window, cx: &mut App) {
        let _ = self
            .0
            .update(cx, |app, cx| app.apply_appearance(window, cx));
    }

    fn notify_settings_page(&self, cx: &mut App) {
        let _ = self.0.update(cx, |app, cx| app.notify_settings_page(cx));
    }

    fn save_preferences(&self, _: &mut Window, _: &mut App) {}

    fn keep_in_view_bounds(
        &self,
        handles: Vec<Option<FocusHandle>>,
        bounds: Vec<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _ = self.0.update(cx, |app, cx| {
            let room = appearance::button_ring_room(cx);
            app.theme_editor.page().controls(handles, room)(bounds, window, cx);
        });
    }

    fn with_state(&self, cx: &App, f: &mut dyn FnMut(&theme_editor::State, &App)) {
        let _ = self.0.read_with(cx, |app, cx| {
            f(&app.theme_editor, cx);
        });
    }

    fn with_state_mut(&self, cx: &mut App, f: &mut dyn FnMut(&mut theme_editor::State, &mut App)) {
        let _ = self.0.update(cx, |app, cx| {
            f(&mut app.theme_editor, cx);
        });
    }

    fn run_save_custom_themes(
        &self,
        themes: Vec<CustomTheme>,
        cx: &mut App,
    ) -> Task<Result<anyhow::Result<Vec<CustomTheme>>, ()>> {
        cx.spawn(async move |_| Ok(Ok(themes)))
    }

    fn prompt_new_theme_path(
        &self,
        _: String,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<PathBuf>, String>> {
        cx.spawn(async move |_| Ok(None))
    }

    fn run_export_job(
        &self,
        _: PathBuf,
        _: Vec<u8>,
        cx: &mut App,
    ) -> Task<Result<anyhow::Result<()>, ()>> {
        cx.spawn(async move |_| Ok(Ok(())))
    }

    fn prompt_import_theme_path(
        &self,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<PathBuf>, String>> {
        cx.spawn(async move |_| Ok(None))
    }

    fn run_import_job(
        &self,
        _: PathBuf,
        cx: &mut App,
    ) -> Task<Result<anyhow::Result<Result<appearance::custom::ImportedTheme, String>>, ()>> {
        cx.spawn(async move |_| Ok(Ok(Err("not configured".into()))))
    }
}

fn open_app(cx: &mut TestAppContext) -> (Entity<TestSettingsHost>, &mut VisualTestContext) {
    open_styled_app(cx, |root| root)
}

fn open_styled_app(
    cx: &mut TestAppContext,
    style: impl FnOnce(Root) -> Root + 'static,
) -> (Entity<TestSettingsHost>, &mut VisualTestContext) {
    cx.executor().allow_parking();
    init_test_env(cx);
    let captured: Rc<RefCell<Option<Entity<TestSettingsHost>>>> = Default::default();
    let output = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| TestSettingsHost::new(window, cx));
        *output.borrow_mut() = Some(app.clone());
        style(Root::new(app, window, cx))
    });
    let app = captured.borrow().as_ref().unwrap().clone();
    cx.simulate_resize(size(px(1440.), px(2400.)));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.apply_appearance(window, cx);
            app.theme_editor.settings_entered();
            app.ensure_cards(cx);
            let ui_page = app.ensure_ui(window, cx).page.clone();
            let first = settings_first_control(
                &app.settings,
                &app.theme_card_focus,
                &app.theme_editor,
                &app.app_focus,
                cx,
            );
            window.focus(&first, cx);
            app.focus_ring.mark(window);
            app.theme_editor.page().reveal_next_focus();
            App::notify(cx, ui_page.entity_id());
        })
    });
    settle(cx);
    (app, cx)
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
}

fn view_node(
    cx: &mut VisualTestContext,
    build: impl Fn(&mut Window, &mut App) -> gpui::accesskit::Node + 'static,
) -> gpui::accesskit::Node {
    struct Probe<F> {
        build: F,
        node: Option<gpui::accesskit::Node>,
    }
    impl<F: Fn(&mut Window, &mut App) -> gpui::accesskit::Node + 'static> Render for Probe<F> {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.node = Some((self.build)(window, cx));
            div()
        }
    }
    let probe = cx.update(|_, cx| cx.new(|_| Probe { build, node: None }));
    let viewport = cx.update(|window, _| window.viewport_size());
    let view = probe.clone();
    cx.draw(point(px(0.), px(0.)), viewport, move |_, _| {
        view.into_any_element()
    });
    probe
        .update(cx, |probe, _| probe.node.take())
        .expect("node built")
}

fn input_node(cx: &mut VisualTestContext, input: &Entity<InputState>) -> gpui::accesskit::Node {
    use gpui::Element as _;
    let mut written = None;
    let viewport = cx.update(|window, _| window.viewport_size());
    cx.draw(point(px(0.), px(0.)), viewport, |window, cx| {
        input.update(cx, |state, cx| {
            let element = Render::render(state, window, cx).into_element();
            let mut node = gpui::accesskit::Node::new(element.a11y_role().unwrap());
            element.write_a11y_info(&mut node);
            written = Some(node);
        });
        div()
    });
    written.expect("the field's element was built")
}

fn text_mark() -> Hsla {
    hsla(0.15, 0.9, 0.5, 1.0)
}

fn drawn(cx: &mut VisualTestContext, selector: String) -> Option<Bounds<Pixels>> {
    shown(cx, selector.leak())
}

fn miniature(
    cx: &mut VisualTestContext,
    app: &Entity<TestSettingsHost>,
    selection: ThemeSelection,
) -> EntityId {
    cx.read(|cx| app.read(cx).theme_preview_body(selection).entity_id())
}

mod columns_popover_tests {
    use super::*;
    use core::prelude::v1::test;

    fn checkbox_node(
        cx: &mut VisualTestContext,
        checkbox: impl Fn() -> Checkbox + 'static,
    ) -> gpui::accesskit::Node {
        view_node(cx, move |window, cx| {
            use gpui::Element as _;
            fn of_type<'a, E: gpui::Element>(
                _witness: &E,
                element: &'a mut AnyElement,
            ) -> Option<&'a mut E> {
                element.downcast_mut()
            }
            let mut outer = RenderOnce::render(checkbox(), window, cx).into_element();
            let (_, mut layout) = outer.request_layout(None, None, window, cx);
            let mut base = (&mut layout as &mut dyn std::any::Any)
                .downcast_mut::<Option<AnyElement>>()
                .and_then(Option::take)
                .expect("the kit's Checkbox renders a base Checkbox");
            let witness = RenderOnce::render(gpui_kit::base::Checkbox::new("witness"), window, cx)
                .into_element();
            let element = of_type(&witness, &mut base).expect("the base element writes the node");
            let mut node = gpui::accesskit::Node::new(element.a11y_role().expect("a role"));
            element.write_a11y_info(&mut node);
            node
        })
    }

    #[gpui::test]
    async fn the_subject_column_checkbox_says_why_it_is_unavailable(cx: &mut TestAppContext) {
        let (_app, cx) = open_app(cx);
        for (index, id) in ColumnId::ALL.into_iter().enumerate() {
            let node = checkbox_node(cx, move || column_checkbox(index, id, true));
            assert_eq!(node.label(), Some(id.label()), "{id:?}");
            if id == ColumnId::Subject {
                assert!(node.is_disabled(), "Subject is announced unavailable");
                assert_eq!(node.description(), Some(ALWAYS_SHOWN), "with its reason");
            } else {
                assert!(!node.is_disabled(), "{id:?} is available");
                assert_eq!(node.description(), None, "{id:?}");
            }
        }
    }
}

mod segment_tests {
    use super::*;
    use core::prelude::v1::test;

    #[gpui::test]
    fn every_density_rests_hovers_and_presses_like_the_shared_helper(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        assert_eq!(
            cx.read(|cx| app.read(cx).settings.density),
            Density::Comfortable
        );
        let selector_of = |wanted: Density| -> &'static str {
            let index = Density::ALL.iter().position(|density| *density == wanted);
            format!("settings-density-{}", index.unwrap()).leak()
        };
        let (selector, comfortable) = (
            selector_of(Density::Compact),
            selector_of(Density::Comfortable),
        );
        let unselected = shown(cx, selector).expect("the Compact density is drawn");
        let card = cx.read(|cx| app.read(cx).theme_editor.card_focus(cx));
        cx.update(|window, cx| window.focus(&card, cx));
        let mut reached = false;
        for _ in 0..24 {
            cx.update(|window, cx| window.focus_next(cx));
            settle(cx);
            if !appearance::painted_button(cx, unselected).1.is_empty() {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "Tab from the Your themes card reaches Compact within 24 stops"
        );
        let compact = cx
            .update(|window, cx| window.focused(cx))
            .expect("a focused density");
        let space = Keystroke::parse("space").expect("a keystroke");
        cx.simulate_event(KeyDownEvent {
            keystroke: space.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(KeyUpEvent { keystroke: space });
        settle(cx);
        assert_eq!(
            cx.read(|cx| app.read(cx).settings.density),
            Density::Compact,
            "Space on the focused density selects Compact"
        );
        for choice in [
            ThemeChoice::Midnight,
            ThemeChoice::Porcelain,
            ThemeChoice::KanagawaLotus,
            ThemeChoice::OneDark,
        ] {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.settings.follow_system = false;
                    app.settings.theme = ThemeSelection::BuiltIn(choice);
                    app.apply_appearance(window, cx);
                });
                window.blur(cx);
            });
            cx.simulate_mouse_move(point(px(0.), px(0.)), None, Modifiers::default());
            settle(cx);
            let segment = shown(cx, selector).expect("the selected density is drawn");
            let other = shown(cx, comfortable).expect("the Comfortable density is drawn");
            let name = format!("{choice:?} Compact density");
            let other_name = format!("{choice:?} Comfortable density");
            appearance::assert_selected_button(
                cx,
                &name,
                segment,
                appearance::SelectedState::Resting,
            );
            appearance::assert_unselected_button(
                cx,
                &other_name,
                other,
                appearance::UnselectedState::Resting,
            );
            cx.simulate_mouse_move(other.center(), None, Modifiers::default());
            settle(cx);
            appearance::assert_unselected_button(
                cx,
                &other_name,
                other,
                appearance::UnselectedState::Hovered,
            );
            cx.simulate_mouse_down(other.center(), MouseButton::Left, Modifiers::default());
            settle(cx);
            appearance::assert_unselected_button(
                cx,
                &other_name,
                other,
                appearance::UnselectedState::Pressed,
            );
            let away = point(px(0.), px(0.));
            cx.simulate_mouse_move(away, Some(MouseButton::Left), Modifiers::default());
            cx.simulate_mouse_up(away, MouseButton::Left, Modifiers::default());
            settle(cx);
            assert_eq!(
                cx.read(|cx| app.read(cx).settings.density),
                Density::Compact,
                "{other_name} released off the segment selects nothing"
            );
            cx.simulate_mouse_move(segment.center(), None, Modifiers::default());
            settle(cx);
            appearance::assert_selected_button(
                cx,
                &name,
                segment,
                appearance::SelectedState::Hovered,
            );
            cx.update(|window, cx| window.focus(&compact, cx));
            settle(cx);
            assert!(
                cx.update(|window, _| compact.is_focused(window)),
                "{name} takes focus back"
            );
            appearance::assert_selected_button(
                cx,
                &name,
                segment,
                appearance::SelectedState::FocusedAndHovered,
            );
        }
    }
}

mod display_row_tests {
    use super::*;
    use core::prelude::v1::test;

    fn segment_focus(
        app: &Entity<TestSettingsHost>,
        setting: DisplaySetting,
        index: usize,
        cx: &mut VisualTestContext,
    ) -> FocusHandle {
        let page = cx.read(|cx| app.read(cx).theme_editor.page().clone());
        cx.update(|_, cx| page.focus((setting.key(), index), cx))
    }

    fn drawn(cx: &mut VisualTestContext, selector: String) -> Bounds<Pixels> {
        let leaked: &'static str = selector.clone().leak();
        shown(cx, leaked).unwrap_or_else(|| panic!("{selector} is drawn"))
    }

    fn keyboard_input(cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("f13");
        settle(cx);
    }

    fn text_size(app: &Entity<TestSettingsHost>, size: u8, cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.interface_text_size = size;
                let code = app.settings.code_text_size;
                appearance::apply_text_sizes(size, code, window, cx);
                app.notify_settings_page(cx);
                cx.notify();
            })
        });
    }

    #[gpui::test]
    fn the_display_rows_draw_whole_at_every_size(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        cx.update(|_, cx| cx.set_reduce_motion(true));
        let page = cx.read(|cx| app.read(cx).theme_editor.page().clone());
        let slack = px(0.5);
        let inside = |inner: Bounds<Pixels>, outer: Bounds<Pixels>| {
            inner.left() + slack >= outer.left()
                && inner.right() <= outer.right() + slack
                && inner.top() + slack >= outer.top()
                && inner.bottom() <= outer.bottom() + slack
        };
        let mut wide_widths = std::collections::HashMap::new();
        let mut failures = Vec::new();
        for (width, height) in [(1480., 973.), (461., 490.)] {
            for text in [11, 13, 18] {
                text_size(&app, text, cx);
                cx.simulate_resize(size(px(width), px(height)));
                settle(cx);
                for setting in DisplaySetting::ALL {
                    let at = format!("{} at {text} pt in {width} × {height}", setting.title());
                    let key = setting.key();
                    let row = drawn(cx, format!("{key}-row"));
                    let view = page.scroll().bounds();
                    let offset = page.scroll().offset();
                    page.scroll().set_offset(point(
                        offset.x,
                        offset.y - (row.top() - view.top() - px(8.)),
                    ));
                    cx.update(|_, cx| app.update(cx, |app, cx| app.notify_settings_page(cx)));
                    settle(cx);
                    let row = drawn(cx, format!("{key}-row"));
                    let group = drawn(cx, format!("{key}-segments"));
                    let title = drawn(cx, format!("setting-title: {}", setting.title()));
                    let card = drawn(cx, "settings-section: Appearance".into());
                    let view = page.scroll().bounds();
                    let segments: Vec<_> = (0..DisplayChoice::ALL.len())
                        .map(|index| drawn(cx, format!("{key}-{index}")))
                        .collect();
                    if !(inside(group, row) && inside(title, row) && inside(row, card)) {
                        failures.push(format!(
                            "{at}: the group {group:?} or title {title:?} leaves the row \
                             {row:?}, or the row the card {card:?}"
                        ));
                    }
                    if !(row.left() + slack >= view.left() && row.right() <= view.right() + slack)
                        || !inside(group, view)
                    {
                        failures.push(format!(
                            "{at}: the row {row:?} or group {group:?} is cut by the view {view:?}"
                        ));
                    }
                    let stacked = title.bottom() <= group.top() + slack
                        && (group.left() - row.left()).abs() <= slack;
                    let beside = title.right() <= group.left() + slack
                        && (group.right() - row.right()).abs() <= slack;
                    if (width < 1000. && !stacked) || (width > 1000. && !beside) {
                        failures.push(format!(
                            "{at}: the group {group:?} is not {} the title {title:?}",
                            if width < 1000. { "below" } else { "beside" }
                        ));
                    }
                    for (index, segment) in segments.iter().enumerate() {
                        if !inside(*segment, group) {
                            failures.push(format!(
                                "{at}: segment {index} {segment:?} leaves its group {group:?}"
                            ));
                        }
                        if (segment.size.height - segments[1].size.height).abs() > slack {
                            failures.push(format!(
                                "{at}: segment {index} is {:?} tall, \"On\" {:?}: a label wraps",
                                segment.size.height, segments[1].size.height
                            ));
                        }
                        let widths = (key, text, index);
                        if width > 1000. {
                            wide_widths.insert(widths, segment.size.width);
                        } else if let Some(wide) = wide_widths.get(&widths)
                            && (segment.size.width - *wide).abs() > slack
                        {
                            failures.push(format!(
                                "{at}: segment {index} is {:?} wide, {wide:?} in the wide \
                                 window: its label is cut",
                                segment.size.width
                            ));
                        }
                    }
                }
            }
        }
        assert_eq!(wide_widths.len(), 2 * 3 * 3, "every wide segment measured");
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[gpui::test]
    fn each_choice_keeps_the_rows_height(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        cx.update(|_, cx| cx.set_reduce_motion(true));
        let mut failures = Vec::new();
        let mut descriptions = std::collections::BTreeSet::new();
        for width in [461., 1480.] {
            for text in [13, 18] {
                text_size(&app, text, cx);
                cx.simulate_resize(size(px(width), px(9000.)));
                settle(cx);
                let rows = |cx: &mut VisualTestContext| {
                    DisplaySetting::ALL.map(|setting| drawn(cx, format!("{}-row", setting.key())))
                };
                let at_rest = rows(cx);
                for setting in DisplaySetting::ALL {
                    for (choice, asks) in [
                        (DisplayChoice::On, false),
                        (DisplayChoice::Off, false),
                        (DisplayChoice::Follow, true),
                        (DisplayChoice::Follow, false),
                    ] {
                        if cfg!(target_os = "macos") && choice == DisplayChoice::Follow {
                            continue;
                        }
                        let at = format!(
                            "{} {choice:?} (asks {asks}) at {text} pt in {width} px",
                            setting.title()
                        );
                        cx.update(|window, cx| {
                            app.update(cx, |app, cx| {
                                match setting {
                                    DisplaySetting::ReduceMotion => {
                                        app.settings.reduce_motion = choice
                                    }
                                    DisplaySetting::IncreaseContrast => {
                                        app.settings.increase_contrast = choice
                                    }
                                }
                                #[cfg(target_os = "linux")]
                                native_accessibility::store_desktop_preferences(
                                    native_accessibility::DisplayPreferences {
                                        reduce_motion: asks,
                                        increase_contrast: asks,
                                        reduce_transparency: false,
                                    },
                                    cx,
                                );
                                app.notify_settings_page(cx);
                                window.refresh();
                            })
                        });
                        settle(cx);
                        let drawn_rows = rows(cx);
                        if drawn_rows != at_rest {
                            failures.push(format!("{at}: {at_rest:?} -> {drawn_rows:?}"));
                        }
                        let shown = setting.description(choice, asks);
                        let read = format!("setting-description: {}. {shown}", setting.title());
                        if !page_shows(cx, read.clone().leak()) {
                            failures.push(format!("{at}: does not read {read:?}"));
                        }
                        descriptions.insert(shown);
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        #[cfg(target_os = "linux")]
        assert_eq!(
            descriptions.len(),
            8,
            "every description drawn: {descriptions:?}"
        );
    }

    #[gpui::test]
    fn tab_reaches_the_six_segments_in_order_and_keeps_each_in_view(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        cx.update(|_, cx| cx.set_reduce_motion(true));
        text_size(&app, 18, cx);
        cx.simulate_resize(size(px(461.), px(490.)));
        settle(cx);
        let page = cx.read(|cx| app.read(cx).theme_editor.page().clone());
        let room = cx.read(appearance::button_ring_room);
        let density = |index: usize, cx: &mut VisualTestContext| {
            cx.update(|_, cx| page.focus(("settings-density", index), cx))
        };
        let first = density(0, cx);
        cx.update(|window, cx| window.focus(&first, cx));
        settle(cx);
        keyboard_input(cx);
        let view = page.scroll().bounds();
        let below = drawn(cx, "settings-density-0".into());
        assert!(
            cx.update(|window, _| first.is_focused(window)) && below.top() > view.bottom(),
            "List density's first segment, {below:?}, holds focus below the page's view, \
             {view:?}, before the first Tab"
        );
        let slack = px(0.01);
        let mut steps = vec![("List density's segment 1".to_owned(), density(1, cx))];
        for setting in DisplaySetting::ALL {
            for index in 0..DisplayChoice::ALL.len() {
                let at = format!("{}'s segment {index}", setting.title());
                steps.push((at, segment_focus(&app, setting, index, cx)));
            }
        }
        for (at, expected) in steps {
            page.take_painted();
            cx.simulate_keystrokes("tab");
            draw(cx);
            assert!(
                cx.update(|window, _| expected.is_focused(window)),
                "Tab reaches {at}"
            );
            let frames = page.take_painted();
            assert!(!frames.is_empty(), "{at}: Tab paints the page");
            for (frame, painted) in frames.iter().enumerate() {
                let ring = painted
                    .control
                    .unwrap_or_else(|| panic!("{at}: frame {frame} draws the focused row"))
                    .dilate(room);
                assert!(
                    ring.top() + slack >= painted.viewport.top()
                        && ring.bottom() <= painted.viewport.bottom() + slack,
                    "{at}: frame {frame} paints the segment's row with its ring's room, \
                         {ring:?}, outside the page, {:?}",
                    painted.viewport
                );
            }
        }
    }

    #[gpui::test]
    fn the_first_key_after_a_click_paints_one_stale_frame_then_its_focus(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        cx.update(|_, cx| cx.set_reduce_motion(true));
        cx.simulate_resize(size(px(1480.), px(973.)));
        settle(cx);
        let page = cx.read(|cx| app.read(cx).theme_editor.page().clone());
        let room = cx.read(appearance::button_ring_room);
        let root = cx.read(|cx| app.read(cx).app_focus.clone());
        let mut revealed = false;
        for key in ["tab", "shift-tab"] {
            let foot = page.scroll().max_offset().y;
            page.scroll().set_offset(point(px(0.), -foot));
            cx.update(|_, cx| app.update(cx, |app, cx| app.notify_settings_page(cx)));
            settle(cx);
            let view = page.scroll().bounds();
            cx.simulate_click(
                point(view.right() - px(24.), view.bottom() - px(24.)),
                Modifiers::default(),
            );
            settle(cx);
            assert!(
                cx.update(|window, _| root.is_focused(window)),
                "the click focuses the window's root"
            );
            let before = page.scroll().offset().y;
            page.take_painted();
            cx.simulate_keystrokes(key);
            draw(cx);
            let focus = cx.update(|window, cx| window.focused(cx));
            assert!(
                focus.as_ref().is_some_and(|focus| *focus != root),
                "{key} moves focus from the root"
            );
            let frames = page.take_painted();
            let Some((stale, after)) = frames.split_first().filter(|(_, after)| !after.is_empty())
            else {
                panic!("{key} paints a stale frame and then more: {frames:?}");
            };
            assert!(
                stale.focus.as_ref().is_some_and(|focus| *focus == root) && stale.offset == before,
                "{key}'s first frame is drawn before focus moves, at the page's offset \
                 {before:?}: {stale:?}"
            );
            let in_page = cx.update(|window, _| page.focused(window)).is_some();
            for (index, painted) in after.iter().enumerate() {
                let frame = index + 1;
                assert!(
                    painted.focus == focus.as_ref().map(FocusHandle::downgrade),
                    "{key}: frame {frame} holds the focus the key moved to: {painted:?}"
                );
                if in_page {
                    let control = painted.control.unwrap_or_else(|| {
                        panic!("{key}: frame {frame} draws the focused control")
                    });
                    assert!(
                        within(control.dilate(room), painted.viewport),
                        "{key}: frame {frame} paints the focused control, {control:?}, with its \
                         ring's room outside the page's view, {:?}",
                        painted.viewport
                    );
                } else {
                    assert_eq!(
                        painted.offset, before,
                        "{key}: frame {frame} leaves the page"
                    );
                }
            }
            revealed |= in_page && page.scroll().offset().y > before;
        }
        assert!(
            revealed,
            "Shift+Tab from the root scrolls the page to its last control"
        );
    }

    fn segment_rows(
        app: &Entity<TestSettingsHost>,
        cx: &mut VisualTestContext,
    ) -> Vec<(String, Vec<(FocusHandle, String)>)> {
        let page = cx.read(|cx| app.read(cx).theme_editor.page().clone());
        let density = (0..Density::ALL.len())
            .map(|index| {
                let focus = cx.update(|_, cx| page.focus(("settings-density", index), cx));
                (focus, format!("settings-density-{index}"))
            })
            .collect();
        let mut rows = vec![("settings-density-row".to_owned(), density)];
        for setting in DisplaySetting::ALL {
            let key = setting.key();
            let segments = (0..DisplayChoice::ALL.len())
                .map(|index| {
                    let focus = segment_focus(app, setting, index, cx);
                    (focus, format!("{key}-{index}"))
                })
                .collect();
            rows.push((format!("{key}-row"), segments));
        }
        rows
    }

    fn ready_tab_onto(
        app: &Entity<TestSettingsHost>,
        cx: &mut VisualTestContext,
        page: &ScrollHandle,
        row: &str,
        segment: &FocusHandle,
        below: bool,
    ) {
        cx.update(|window, cx| {
            window.focus(segment, cx);
            window.focus_prev(cx);
        });
        settle(cx);
        let at = drawn(cx, row.to_owned());
        let view = page.bounds();
        let shift = if below {
            view.bottom() + px(8.) - at.top()
        } else {
            view.top() - px(8.) - at.bottom()
        };
        let offset = page.offset();
        page.set_offset(point(offset.x, offset.y + shift));
        cx.update(|_, cx| app.update(cx, |app, cx| app.notify_settings_page(cx)));
        settle(cx);
        let at = drawn(cx, row.to_owned());
        assert!(
            if below {
                at.top() > view.bottom()
            } else {
                at.bottom() < view.top()
            },
            "{row} at {at:?} lies {} the page's view {view:?}",
            if below { "below" } else { "above" }
        );
    }

    fn within(bounds: Bounds<Pixels>, view: Bounds<Pixels>) -> bool {
        let slack = px(0.01);
        bounds.top() + slack >= view.top() && bounds.bottom() <= view.bottom() + slack
    }

    #[gpui::test]
    fn tab_onto_a_segment_shows_its_whole_row(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        cx.update(|_, cx| cx.set_reduce_motion(true));
        let page = cx.read(|cx| app.read(cx).theme_editor.page().clone());
        let room = cx.read(appearance::button_ring_room);
        let rows = segment_rows(&app, cx);
        keyboard_input(cx);
        let mut failures = Vec::new();
        let mut steps = 0;
        for (width, height) in [(1480., 973.), (461., 490.)] {
            for text in [13, 18] {
                text_size(&app, text, cx);
                cx.simulate_resize(size(px(width), px(height)));
                settle(cx);
                for (row, segments) in &rows {
                    for (focus, segment) in segments {
                        let at = format!("{segment} at {text} pt in {width} × {height}");
                        ready_tab_onto(&app, cx, page.scroll(), row, focus, true);
                        page.take_painted();
                        cx.simulate_keystrokes("tab");
                        draw(cx);
                        steps += 1;
                        if !cx.update(|window, _| focus.is_focused(window)) {
                            failures.push(format!("{at}: Tab does not focus the segment"));
                            continue;
                        }
                        let frames = page.take_painted();
                        if frames.is_empty() {
                            failures.push(format!("{at}: Tab paints nothing"));
                        }
                        for (frame, painted) in frames.iter().enumerate() {
                            match painted.control {
                                Some(shown) if within(shown.dilate(room), painted.viewport) => {}
                                shown => failures.push(format!(
                                    "{at}: frame {frame} paints the focused row {shown:?} \
                                     outside the page {:?}",
                                    painted.viewport
                                )),
                            }
                        }
                        let view = page.scroll().bounds();
                        let shown_row = drawn(cx, row.clone());
                        if !within(shown_row.dilate(room), view) {
                            failures.push(format!(
                                "{at}: the row {shown_row:?}, with the ring's room, \
                                 leaves the page {view:?}"
                            ));
                        }
                        let shown_segment = drawn(cx, segment.clone());
                        if !within(shown_segment.dilate(room), view) {
                            failures.push(format!(
                                "{at}: the segment {shown_segment:?} with its ring \
                                 leaves the page {view:?}"
                            ));
                        }
                        if !cx.update(|window, _| focus.is_focused(window)) {
                            failures.push(format!("{at}: the reveal moves focus"));
                        }
                    }
                }
            }
        }
        assert_eq!(steps, 4 * 8, "every segment reached at every size");
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[gpui::test]
    fn a_row_taller_than_the_page_shows_its_focused_segment(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        cx.update(|_, cx| cx.set_reduce_motion(true));
        let page = cx.read(|cx| app.read(cx).theme_editor.page().clone());
        let room = cx.read(appearance::button_ring_room);
        let rows = segment_rows(&app, cx);
        text_size(&app, 18, cx);
        keyboard_input(cx);
        let mut failures = Vec::new();
        let mut steps = 0;
        for width in [461., 1480.] {
            let height = px(490.);
            cx.simulate_resize(size(px(width), height));
            settle(cx);
            let one = drawn(cx, rows[0].1[0].1.clone()).size.height;
            let chrome = height - page.scroll().bounds().size.height;
            cx.simulate_resize(size(px(width), chrome + one + room * 2. + px(12.)));
            settle(cx);
            let view = page.scroll().bounds().size.height;
            for (row, _) in &rows {
                let tall = drawn(cx, row.clone()).size.height;
                assert!(
                    tall + room * 2. > view && one + room * 2. <= view,
                    "{row}, {tall:?} tall, does not fit the page's view, {view:?}, \
                     which holds a segment, {one:?}"
                );
            }
            for (row, segments) in &rows {
                for (focus, segment) in segments {
                    for below in [true, false] {
                        let at = format!(
                            "{segment} at {width} px from {}",
                            if below { "below" } else { "above" }
                        );
                        ready_tab_onto(&app, cx, page.scroll(), row, focus, below);
                        page.take_painted();
                        cx.simulate_keystrokes("tab");
                        draw(cx);
                        steps += 1;
                        if !cx.update(|window, _| focus.is_focused(window)) {
                            failures.push(format!("{at}: Tab does not focus the segment"));
                            continue;
                        }
                        let frames = page.take_painted();
                        if frames.is_empty() {
                            failures.push(format!("{at}: Tab paints nothing"));
                        }
                        for (frame, painted) in frames.iter().enumerate() {
                            match painted.control {
                                Some(shown) if within(shown.dilate(room), painted.viewport) => {}
                                shown => failures.push(format!(
                                    "{at}: frame {frame} paints the focused segment {shown:?} \
                                     with its ring outside the page {:?}",
                                    painted.viewport
                                )),
                            }
                        }
                        let view = page.scroll().bounds();
                        let shown = drawn(cx, segment.clone());
                        if !within(shown.dilate(room), view) {
                            failures.push(format!(
                                "{at}: the segment {shown:?} with its ring leaves the \
                                 page {view:?}"
                            ));
                        }
                    }
                }
            }
        }
        assert_eq!(steps, 2 * 8 * 2, "every segment reached from both sides");
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    fn segment_node(segment: Button, window: &mut Window, cx: &mut App) -> gpui::accesskit::Node {
        use gpui::Element as _;
        fn of_type<'a, E: gpui::Element>(
            _witness: &E,
            element: &'a mut AnyElement,
        ) -> Option<&'a mut E> {
            element.downcast_mut()
        }
        let mut outer = RenderOnce::render(segment, window, cx).into_element();
        let (_, mut layout) = outer.request_layout(None, None, window, cx);
        let mut base = (&mut layout as &mut dyn std::any::Any)
            .downcast_mut::<Option<AnyElement>>()
            .and_then(Option::take)
            .expect("the kit's Button renders a base Button");
        let witness = RenderOnce::render(
            gpui_kit::base::Button::new("segment-node-witness"),
            window,
            cx,
        )
        .into_element();
        let element = of_type(&witness, &mut base).expect("the base Button writes the node");
        let mut node = gpui::accesskit::Node::new(element.a11y_role().expect("a role"));
        element.write_a11y_info(&mut node);
        node
    }

    #[gpui::test]
    fn each_segment_names_its_setting_and_choice_and_toggles_the_selected(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        cx.simulate_resize(size(px(1480.), px(9000.)));
        settle(cx);
        let follow = if cfg!(target_os = "macos") {
            "Follow the system"
        } else {
            "Follow the desktop"
        };
        for setting in DisplaySetting::ALL {
            let names = [follow, "On", "Off"].map(|label| format!("{}: {label}", setting.title()));
            for (selected, choice) in DisplayChoice::ALL.into_iter().enumerate() {
                let segment = drawn(cx, format!("{}-{selected}", setting.key()));
                cx.simulate_click(segment.center(), Modifiers::default());
                settle(cx);
                assert_eq!(cx.read(|cx| setting.choice(&app.read(cx).settings)), choice);
                page_shows(cx, "settings-section: Appearance");
                for (index, name) in names.iter().enumerate() {
                    let selector = format!("{}-{index}", setting.key());
                    assert_eq!(
                        segment_built(&selector),
                        Some((name.clone(), index == selected)),
                        "{selector} with {choice:?} chosen"
                    );
                    let focus = segment_focus(&app, setting, index, cx);
                    let node = view_node(cx, move |window, cx| {
                        segment_node(
                            crate::settings_widgets::display_segment(
                                setting,
                                index,
                                index == selected,
                                &focus,
                            ),
                            window,
                            cx,
                        )
                    });
                    assert_eq!(
                        (node.role(), node.label(), node.toggled()),
                        (
                            gpui::accesskit::Role::Button,
                            Some(name.as_str()),
                            Some(if index == selected {
                                gpui::accesskit::Toggled::True
                            } else {
                                gpui::accesskit::Toggled::False
                            })
                        ),
                        "{selector}'s node with {choice:?} chosen"
                    );
                }
            }
        }
    }
}

mod picker_tests {
    use super::*;
    use core::prelude::v1::test;

    #[gpui::test]
    async fn assistive_technology_reaches_only_the_settings_drawn(cx: &mut TestAppContext) {
        use gpui::accesskit::{Node, Rect};

        let (_app, cx) = open_app(cx);
        let mut selectors: Vec<String> = ThemeChoice::ALL
            .iter()
            .map(|choice| format!("settings-theme-{}", *choice as usize))
            .collect();
        selectors.extend((0..4).map(|index| format!("settings-density-{index}")));
        selectors.extend(
            [
                "settings-theme-omarchy",
                "follow-system-switch",
                "code-font-switch",
                "custom-themes-new",
                "custom-themes-import",
                "save-external-editor",
                "save-external-terminal",
                "save-default-branch",
            ]
            .map(str::to_owned),
        );
        let physical = |cx: &mut VisualTestContext, bounds: Bounds<Pixels>| {
            let scale = cx.update(|window, _| f64::from(window.scale_factor()));
            Rect {
                x0: f64::from(f32::from(bounds.left())) * scale,
                y0: f64::from(f32::from(bounds.top())) * scale,
                x1: f64::from(f32::from(bounds.right())) * scale,
                y1: f64::from(f32::from(bounds.bottom())) * scale,
            }
        };
        let meets = |a: Rect, b: Rect| !a.intersect(b).is_empty();
        let close = |a: Rect, b: Rect| {
            [(a.x0, b.x0), (a.y0, b.y0), (a.x1, b.x1), (a.y1, b.y1)]
                .iter()
                .all(|(a, b)| (a - b).abs() < 0.01)
        };

        for (width, height) in [(640., 490.), (461., 490.)] {
            let at = format!("{width} × {height}");
            cx.simulate_resize(size(px(width), px(height)));
            settle(cx);
            written::forget();
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            let window = physical(
                cx,
                Bounds::new(point(px(0.), px(0.)), size(px(width), px(height))),
            );
            let page = cx
                .debug_bounds("settings-scroll")
                .expect("Settings is drawn");
            let drawn = physical(
                cx,
                page.intersect(&Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(width), px(height)),
                )),
            );
            let mut controls: Vec<(String, Rect)> = selectors
                .iter()
                .filter_map(|selector| {
                    cx.debug_bounds(selector.clone().leak())
                        .map(|bounds| (selector.clone(), physical(cx, bounds)))
                })
                .collect();
            controls.sort_by(|a, b| (a.1.y0, a.1.x0).partial_cmp(&(b.1.y0, b.1.x0)).unwrap());
            assert!(
                controls.len() > 20 && controls.iter().any(|(_, bounds)| !meets(*bounds, drawn)),
                "at {at} the page runs past the window: {controls:?}"
            );

            let mut tree = written::Assembly::default().written("settings-scroll", None);
            let parent = if tree.has("settings-scroll") {
                "settings-scroll"
            } else {
                tree = tree.written("gitturtle-page", None);
                "gitturtle-page"
            };
            for (selector, bounds) in &controls {
                let mut control = Node::new(Role::Button);
                control.set_label(selector.clone());
                control.set_bounds(*bounds);
                tree = tree.node(selector, control, Some(parent));
            }
            let found = reachable(tree.tree(window, None));
            let reached: Vec<_> = found
                .iter()
                .filter(|node| {
                    node.label
                        .as_ref()
                        .is_some_and(|label| selectors.contains(label))
                })
                .collect();
            for node in &reached {
                let bounds = node.bounds.expect("bounds");
                let clip = node.clip.unwrap_or(window);
                let index = controls
                    .iter()
                    .position(|(selector, _)| Some(selector) == node.label.as_ref())
                    .unwrap();
                let neighbour = [index.checked_sub(1), Some(index + 1)]
                    .into_iter()
                    .flatten()
                    .filter_map(|other| controls.get(other))
                    .any(|(_, other)| meets(*other, clip));
                assert!(
                    meets(bounds, clip) || neighbour,
                    "at {at} {:?} at {bounds:?} is reached, wholly outside its clipping ancestor {clip:?}",
                    node.label
                );
            }
            for node in &reached {
                assert!(
                    node.clip.is_some_and(|clip| close(clip, drawn)),
                    "at {at} {:?} is clipped to {:?}; the window draws {drawn:?} of the page",
                    node.label,
                    node.clip
                );
            }
            for (selector, bounds) in &controls {
                if meets(*bounds, drawn) {
                    assert!(
                        reached
                            .iter()
                            .any(|node| node.label.as_ref() == Some(selector)),
                        "at {at} the drawn {selector} is in reach"
                    );
                }
            }
        }
    }

    #[gpui::test]
    fn a_selected_caption_starts_level_with_its_row(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        let mut dawn = CustomTheme::from_base(1, "Dawn Chorus", ThemeChoice::RosePineDawn);
        dawn.palette.muted = dawn.palette.canvas;
        assert!(!dawn.palette.readability_issues().is_empty());
        let themes = std::iter::once(dawn)
            .chain(
                (2..=4)
                    .map(|id| CustomTheme::from_base(id, format!("Seed {id}"), ThemeChoice::Nord)),
            )
            .collect();
        let code = cx.read(|cx| app.read(cx).settings.code_text_size);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.set_custom_themes(themes, cx);
                app.settings.theme = ThemeSelection::Custom(1);
                app.apply_appearance(window, cx);
            })
        });
        settle(cx);
        let selected = miniature(cx, &app, ThemeSelection::Custom(1));
        for interface in [11, 12, 13, 18] {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.settings.interface_text_size = interface;
                    appearance::apply_text_sizes(interface, code, window, cx);
                    app.notify_settings_page(cx);
                    cx.notify();
                })
            });
            settle(cx);
            let badge = drawn(cx, format!("theme-check-{selected}"))
                .unwrap_or_else(|| panic!("at {interface} pt the selected card has its badge"));
            let name = drawn(cx, format!("theme-name-{selected}")).expect("a name");
            assert_eq!(
                badge.size.height, name.size.height,
                "at {interface} pt the badge is the name's line"
            );
            assert!(drawn(cx, format!("theme-warning-{selected}")).is_some());
            let card = |cx: &mut VisualTestContext, id: u32| {
                drawn(cx, format!("settings-custom-theme-{id}")).expect("the card is drawn")
            };
            let caption = drawn(cx, format!("theme-caption-{selected}")).expect("a caption");
            let row = card(cx, 1).top();
            let beside = (2..=4)
                .filter(|id| card(cx, *id).top() == row)
                .collect::<Vec<_>>();
            assert!(beside.len() >= 2, "at {interface} pt: {beside:?}");
            for id in beside {
                let neighbour = miniature(cx, &app, ThemeSelection::Custom(id));
                assert!(drawn(cx, format!("theme-check-{neighbour}")).is_none());
                let beside = drawn(cx, format!("theme-caption-{neighbour}")).expect("a caption");
                assert_eq!(
                    caption.top(),
                    beside.top(),
                    "at {interface} pt the selected caption {caption:?} starts level with \
                     Seed {id}'s {beside:?}"
                );
            }
        }
    }

    #[gpui::test]
    fn keyboard_focus_rings_the_picker_card_outside_its_border(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        cx.update(|window, _| window.activate_window());
        let selected = cx
            .read(|cx| app.read(cx).selected_theme_card(cx))
            .expect("a card is selected");
        let selector = |selection: ThemeSelection| match selection {
            ThemeSelection::BuiltIn(choice) => format!("settings-theme-{}", choice as usize),
            ThemeSelection::Custom(id) => format!("settings-custom-theme-{id}"),
            ThemeSelection::Omarchy => "settings-theme-omarchy".into(),
        };
        let focused = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                ThemeChoice::ALL
                    .into_iter()
                    .map(ThemeSelection::BuiltIn)
                    .find(|choice| app.read(cx).theme_card_focus(*choice).is_focused(window))
            })
        };
        let ring = |cx: &mut VisualTestContext| {
            page_shows(cx, "theme-card-focus-ring");
            cx.debug_bounds("theme-card-focus-ring")
        };
        let device = cx.update(|window, _| px(1. / window.scale_factor()));
        let around = |ring: Bounds<Pixels>, card: Bounds<Pixels>| {
            let outset = card.dilate(px(3.));
            [
                (ring.left(), outset.left()),
                (ring.top(), outset.top()),
                (ring.right(), outset.right()),
                (ring.bottom(), outset.bottom()),
            ]
            .into_iter()
            .all(|(edge, expected)| (edge - expected).abs() <= device)
        };

        let handle = cx.read(|cx| app.read(cx).theme_card_focus(selected).clone());
        cx.update(|window, cx| window.focus(&handle, cx));
        settle(cx);
        cx.simulate_keystrokes("tab");
        cx.simulate_keystrokes("shift-tab");
        settle(cx);
        assert_eq!(focused(cx), Some(selected));
        let card = drawn(cx, selector(selected)).expect("the selected card is drawn");
        let drawn_ring = ring(cx).expect("the focused selected card draws the ring");
        assert!(around(drawn_ring, card), "{drawn_ring:?} around {card:?}");
        let clear = |cx: &mut VisualTestContext, ring: Bounds<Pixels>| {
            for other in ThemeChoice::ALL.map(ThemeSelection::BuiltIn) {
                if other != selected {
                    let other = drawn(cx, selector(other)).expect("every card is drawn");
                    assert!(
                        !ring.intersects(&other),
                        "{ring:?} stays in the gap beside {other:?}"
                    );
                }
            }
        };
        clear(cx, drawn_ring);

        cx.simulate_keystrokes("tab");
        settle(cx);
        let next = focused(cx).expect("Tab reaches the next card");
        assert_ne!(next, selected);
        let next_card = drawn(cx, selector(next)).expect("the next card is drawn");
        let drawn_ring = ring(cx).expect("the focused card draws the ring");
        assert!(
            around(drawn_ring, next_card),
            "{drawn_ring:?} around {next_card:?}"
        );
        assert!(!around(drawn_ring, card));
        assert_eq!(
            drawn(cx, selector(selected)),
            Some(card),
            "the ring's box does not move the card it holds"
        );

        cx.simulate_click(card.center(), Modifiers::default());
        settle(cx);
        assert_eq!(focused(cx), Some(next));
        assert_eq!(ring(cx), None);

        cx.simulate_resize(size(px(1000.), px(2400.)));
        settle(cx);
        let resting = drawn(cx, selector(selected)).expect("the selected card is drawn");
        cx.simulate_keystrokes("shift-tab");
        settle(cx);
        assert_eq!(focused(cx), Some(selected));
        assert_eq!(drawn(cx, selector(selected)), Some(resting));
        let drawn_ring = ring(cx).expect("the focused selected card draws the ring");
        assert!(
            around(drawn_ring, resting),
            "{drawn_ring:?} around {resting:?}"
        );
        clear(cx, drawn_ring);
    }

    #[cfg(target_os = "linux")]
    #[gpui::test]
    fn the_code_font_switch_saves_the_choice_and_starts_the_lookup(cx: &mut TestAppContext) {
        use gitturtle_ui::desktop_text::{self, SystemCodeFont};

        let (app, cx) = open_app(cx);
        cx.update(|_, cx| drop(desktop_text::start(false, cx)));
        settle(cx);
        let state = |cx: &mut VisualTestContext| {
            cx.read(|cx| {
                (
                    app.read(cx).settings.system_code_font,
                    desktop_text::system_code_font(cx),
                    gpui_kit::component::Theme::global(cx)
                        .mono_font_family
                        .to_string(),
                )
            })
        };
        let toggle = |cx: &mut VisualTestContext| {
            let switch = shown(cx, "code-font-switch").expect("Linux Settings offers the switch");
            cx.simulate_click(switch.center(), Modifiers::default());
            settle(cx);
        };
        let bundled = gitturtle_ui::mono().to_string();
        assert_eq!(state(cx), (false, SystemCodeFont::Off, bundled.clone()));
        toggle(cx);
        assert_eq!(state(cx), (true, SystemCodeFont::Pending, bundled.clone()));
        toggle(cx);
        assert_eq!(state(cx), (false, SystemCodeFont::Off, bundled));
    }

    #[cfg(target_os = "linux")]
    #[gpui::test]
    fn the_code_font_row_describes_off_pending_and_on(cx: &mut TestAppContext) {
        use gitturtle_ui::desktop_text;

        let (_app, cx) = open_app(cx);
        cx.update(|_, cx| drop(desktop_text::start(false, cx)));
        settle(cx);
        let describes = |cx: &mut VisualTestContext, description: &str| {
            assert!(page_shows(cx, "code-font-switch"));
            let built = switch_built("settings-system-code-font").map(|(_, built)| built);
            let state = cx.read(desktop_text::system_code_font);
            assert_eq!(
                built.as_deref(),
                Some(description),
                "the switch's description while {state:?}"
            );
        };
        let toggle = |cx: &mut VisualTestContext| {
            let switch = shown(cx, "code-font-switch").expect("Linux Settings offers the switch");
            cx.simulate_click(switch.center(), Modifiers::default());
            settle(cx);
        };
        let lookup = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| desktop_text::code_font_lookup_generation(cx))
        };
        let answer =
            |cx: &mut VisualTestContext, generation: u64, found: Result<SharedString, String>| {
                let changed =
                    cx.update(|_, cx| desktop_text::answer_code_font_lookup(generation, found, cx));
                settle(cx);
                changed
            };
        let bundled = gitturtle_ui::mono();
        let off = format!(
            "Code uses the bundled {bundled}. Turn on to use fontconfig's monospace font when it is fixed-width."
        );
        let pending = "Looking up the desktop's monospace font…";
        describes(cx, &off);
        toggle(cx);
        describes(cx, pending);
        let first = lookup(cx);
        assert_ne!(first, 0, "a lookup runs while the setting is on");
        assert!(answer(cx, first, Ok("Desktop Mono".into())));
        describes(cx, "Code uses Desktop Mono, the desktop's monospace font.");

        toggle(cx);
        describes(cx, &off);
        assert!(!answer(cx, first, Ok("Other Mono".into())));
        describes(cx, &off);

        toggle(cx);
        let second = lookup(cx);
        assert_ne!(second, first);
        assert!(!answer(cx, first, Ok("Desktop Mono".into())));
        describes(cx, pending);
        let reason = "Proportional Sans is not monospace.";
        assert!(answer(cx, second, Err(reason.into())));
        describes(cx, &format!("{reason} Code uses the bundled {bundled}."));
    }

    #[cfg(target_os = "linux")]
    struct StandIn(tempfile::TempDir);

    #[cfg(target_os = "linux")]
    impl StandIn {
        const SCRIPT: &str = r#"d=$1; shift
mkdir "$d/running" 2>/dev/null || echo overlap >> "$d/overlap"
echo "$$ $*" >> "$d/log"
case "$*" in
*sans-serif) printf 'True|1' ;;
*monospace) while [ -d "$d" ] && [ ! -e "$d/family" ]; do sleep 0.005; done; cat "$d/family" 2>/dev/null ;;
esac
rmdir "$d/running""#;

        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }

        fn program(&self) -> Box<dyn Fn() -> std::process::Command + Send> {
            let dir = self.0.path().to_owned();
            Box::new(move || {
                let mut command = std::process::Command::new("sh");
                command.args(["-c", Self::SCRIPT, "fc-match"]).arg(&dir);
                command
            })
        }

        fn answer(&self, family: &str) {
            let staged = self.0.path().join("family.staged");
            std::fs::write(&staged, family).unwrap();
            std::fs::rename(staged, self.0.path().join("family")).unwrap();
        }

        fn queries(&self) -> Vec<(i32, String)> {
            std::fs::read_to_string(self.0.path().join("log"))
                .unwrap_or_default()
                .lines()
                .map(|line| {
                    let (pid, args) = line.split_once(' ').unwrap();
                    let pattern = args.rsplit(' ').next().unwrap().to_owned();
                    (pid.parse().unwrap(), pattern)
                })
                .collect()
        }

        fn code_font_queries(&self) -> usize {
            self.queries()
                .iter()
                .filter(|(_, pattern)| pattern == "monospace")
                .count()
        }

        fn reaped(&self) -> bool {
            self.queries()
                .iter()
                .all(|(pid, _)| gitturtle_ui::desktop_text::reaped(*pid))
        }
    }

    #[cfg(target_os = "linux")]
    fn run_code_font_lookup(
        program: Box<dyn Fn() -> std::process::Command + Send>,
        cx: &mut App,
    ) -> Task<()> {
        let text = gpui_kit::TextSystem::new(std::sync::Arc::new(
            gpui_wgpu::CosmicTextSystem::new_without_system_fonts("IBM Plex Sans"),
        ));
        text.add_fonts(gitturtle_ui::desktop_text::code_font_faces())
            .unwrap();
        gitturtle_ui::desktop_text::run_code_font_lookup_with_text(
            program,
            std::sync::Arc::new(text),
            cx,
        )
    }

    #[cfg(target_os = "linux")]
    #[gpui::test]
    fn the_code_font_row_stays_pending_through_a_slow_lookup(cx: &mut TestAppContext) {
        use gitturtle_ui::desktop_text::{self, CODE_FONT_WAIT, SystemCodeFont};
        use std::time::Duration;

        let (_app, cx) = open_app(cx);
        cx.update(|_, cx| drop(desktop_text::start(false, cx)));
        settle(cx);
        let describes = |cx: &mut VisualTestContext, description: &str| {
            assert!(page_shows(cx, "code-font-switch"));
            let built = switch_built("settings-system-code-font").map(|(_, built)| built);
            let state = cx.read(desktop_text::system_code_font);
            assert_eq!(
                built.as_deref(),
                Some(description),
                "the switch's description while {state:?}"
            );
        };
        let toggle = |cx: &mut VisualTestContext| {
            let switch = shown(cx, "code-font-switch").expect("Linux Settings offers the switch");
            cx.simulate_click(switch.center(), Modifiers::default());
            settle(cx);
        };
        let lookup = |cx: &mut VisualTestContext, fake: &StandIn| {
            let program = fake.program();
            cx.update(|_, cx| run_code_font_lookup(program, cx))
        };
        let until = |cx: &mut VisualTestContext, done: &dyn Fn(&mut VisualTestContext) -> bool| {
            let started = std::time::Instant::now();
            while !done(cx) {
                assert!(started.elapsed() < Duration::from_secs(30), "timed out");
                desktop_text::pass_real_time(&cx.executor());
                settle(cx);
            }
        };
        let started = |cx: &mut VisualTestContext, fake: &StandIn| {
            let since = std::time::Instant::now();
            while fake.code_font_queries() != 1 {
                assert!(since.elapsed() < Duration::from_secs(30), "timed out");
                desktop_text::pass_real_time_only(&cx.executor());
                settle(cx);
            }
        };
        let pass = |cx: &mut VisualTestContext, time: Duration| {
            cx.executor().advance_clock(time);
            settle(cx);
        };
        let code_family = |cx: &mut VisualTestContext| {
            cx.read(|cx| {
                gpui_kit::component::Theme::global(cx)
                    .mono_font_family
                    .to_string()
            })
        };
        let bundled = gitturtle_ui::mono();
        let pending = "Looking up the desktop's monospace font…";

        toggle(cx);
        let slow = StandIn::new();
        let _slow = lookup(cx, &slow);
        started(cx, &slow);
        pass(cx, Duration::from_millis(1500));
        describes(cx, pending);
        slow.answer(bundled);
        until(cx, &|cx| {
            cx.read(desktop_text::system_code_font) != SystemCodeFont::Pending
        });
        describes(
            cx,
            &format!("Code uses {bundled}, the desktop's monospace font."),
        );
        assert_eq!(
            cx.read(desktop_text::system_code_font),
            SystemCodeFont::Loaded(bundled.into())
        );
        assert_eq!(code_family(cx), bundled);
        assert!(slow.reaped());

        toggle(cx);
        toggle(cx);
        let stale = cx.update(|_, cx| desktop_text::code_font_lookup_generation(cx));
        let stopped = StandIn::new();
        let _stopped = lookup(cx, &stopped);
        started(cx, &stopped);
        toggle(cx);
        toggle(cx);
        until(cx, &|_| stopped.reaped());
        stopped.answer(bundled);
        pass(cx, Duration::from_millis(100));
        describes(cx, pending);
        assert!(!cx.update(|_, cx| {
            desktop_text::answer_code_font_lookup(stale, Ok("Desktop Mono".into()), cx)
        }));
        settle(cx);
        describes(cx, pending);

        let silent = StandIn::new();
        let _silent = lookup(cx, &silent);
        started(cx, &silent);
        pass(cx, CODE_FONT_WAIT - Duration::from_millis(50));
        describes(cx, pending);
        pass(cx, Duration::from_millis(50));
        describes(
            cx,
            &format!("fontconfig did not answer. Code uses the bundled {bundled}."),
        );
        assert_eq!(code_family(cx), bundled);
        assert!(silent.reaped());
    }

    #[cfg(target_os = "linux")]
    #[gpui::test]
    fn the_omarchy_card_selects_and_locks_follow_system(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("current");
        std::fs::create_dir_all(root.join("theme")).unwrap();
        let colors = include_bytes!("../../app/tests/fixtures/omarchy/tokyo-night.toml");
        std::fs::write(root.join("theme/colors.toml"), colors).unwrap();
        std::fs::write(root.join("theme.name"), "tokyo-night\n").unwrap();
        cx.update(|cx| drop(appearance::omarchy::install(Some(root.clone()), cx)));
        let (app, cx) = open_app(cx);
        settle(cx);
        let omarchy = ThemeSelection::Omarchy;
        let mapped = cx.read(|cx| appearance::omarchy::card(cx).unwrap().palette);
        assert_ne!(mapped, ThemeChoice::default().palette());

        let group = |cx: &mut VisualTestContext, key: &str| {
            drawn(cx, format!("settings-theme-group-{key}")).expect("a group title")
        };
        let desktop = group(cx, "desktop");
        let card = drawn(cx, "settings-theme-omarchy".into()).expect("the Omarchy card");
        let light = group(cx, "light");
        assert!(desktop.bottom() <= card.top() && card.bottom() <= light.top());
        assert!(light.bottom() <= group(cx, "dark").top());
        assert!(
            cx.read(|cx| app.read(cx).card_names.borrow().clone())
                .contains(&("settings-theme-omarchy".into(), "Omarchy theme".into()))
        );
        let caption = |cx: &mut VisualTestContext| {
            cx.read(|cx| {
                let app = app.read(cx);
                let key = app.theme_card_body(omarchy).read(cx).key.clone().unwrap();
                (
                    key.name.to_string(),
                    key.description.to_string(),
                    key.palette,
                )
            })
        };
        let tag = |cx: &mut VisualTestContext| {
            cx.read(|cx| {
                let app = app.read(cx);
                let key = app.theme_card_body(omarchy).read(cx).key.clone().unwrap();
                key.tag.map(|tag| tag.to_string())
            })
        };
        let named = |cx: &mut VisualTestContext| {
            page_shows(cx, "settings-theme-omarchy");
            cx.read(|cx| {
                app.read(cx)
                    .card_names
                    .borrow()
                    .iter()
                    .find(|(selector, _)| selector == "settings-theme-omarchy")
                    .map(|(_, name)| name.clone())
            })
        };
        assert_eq!(
            caption(cx),
            ("Omarchy".into(), "Follows Tokyo Night".into(), mapped)
        );
        assert_eq!(tag(cx), None);
        assert_eq!(named(cx).as_deref(), Some("Omarchy theme"));
        assert!(!page_shows(cx, "settings-theme-omarchy-reason"));
        assert_eq!(
            cx.read(|cx| app.read(cx).theme_preview_body(omarchy).read(cx).palette()),
            mapped
        );

        let follow = |cx: &mut VisualTestContext| {
            page_shows(cx, "follow-system-switch");
            let row = cx.read(|cx| app.read(cx).follow_system_row.borrow().clone().unwrap());
            (row.0, row.1, row.2.to_string())
        };
        let toggle_follow = |cx: &mut VisualTestContext| {
            let switch = shown(cx, "follow-system-switch").expect("the Follow system switch");
            cx.simulate_click(switch.center(), Modifiers::default());
            settle(cx);
        };
        let choose = |cx: &mut VisualTestContext, selector: &str| {
            let card = shown(cx, selector.to_owned().leak()).expect("a picker card");
            cx.simulate_click(card.center(), Modifiers::default());
            settle(cx);
        };
        let unlocked = "Braden in Light Mode; your selected dark palette in Dark Mode.";
        toggle_follow(cx);
        assert!(cx.read(|cx| app.read(cx).settings.follow_system));
        assert_eq!(follow(cx), (true, false, unlocked.into()));

        choose(cx, "settings-theme-omarchy");
        let state = |cx: &mut VisualTestContext| {
            cx.read(|cx| {
                let app = app.read(cx);
                (
                    app.settings.theme,
                    app.settings.follow_system,
                    app.selected_theme_card(cx),
                )
            })
        };
        assert_eq!(state(cx), (omarchy, false, Some(omarchy)));
        assert_eq!(cx.read(palette), mapped);
        let locked = (false, true, "Omarchy follows your desktop theme".to_owned());
        assert_eq!(follow(cx), locked);
        let miniature = miniature(cx, &app, omarchy);
        assert!(drawn(cx, format!("theme-check-{miniature}")).is_some());
        toggle_follow(cx);
        assert_eq!(state(cx), (omarchy, false, Some(omarchy)));
        assert_eq!(follow(cx), locked);

        std::fs::remove_file(root.join("theme/colors.toml")).unwrap();
        cx.update(|_, cx| appearance::omarchy::refresh(cx));
        settle(cx);
        let card = drawn(cx, "settings-theme-omarchy".into()).expect("the card stays");
        assert_eq!(caption(cx).1, "Keeping Tokyo Night");
        assert_eq!(tag(cx).as_deref(), Some("Unavailable"));
        assert_eq!(
            named(cx).as_deref(),
            Some("Omarchy theme, unavailable: colors.toml is missing. Keeping Tokyo Night.")
        );
        let reason = drawn(cx, "settings-theme-omarchy-reason".into()).expect("the reason");
        assert!(card.bottom() <= reason.top() && reason.bottom() <= group(cx, "light").top());
        assert_eq!(
            cx.read(|cx| appearance::omarchy::card(cx).unwrap().reason),
            Some("colors.toml is missing.".into())
        );
        assert_eq!(cx.read(palette), mapped);
        let kept = caption(cx).1;
        assert!(appearance::omarchy::every_description("Tokyo Night").contains(&kept));
        omarchy_captions_fit(cx, &app);

        choose(
            cx,
            &format!("settings-theme-{}", ThemeChoice::Nord as usize),
        );
        assert_eq!(
            state(cx),
            (
                ThemeSelection::BuiltIn(ThemeChoice::Nord),
                false,
                Some(ThemeSelection::BuiltIn(ThemeChoice::Nord))
            )
        );
        assert_eq!(follow(cx), (false, false, unlocked.into()));
        assert!(!page_shows(cx, "settings-theme-omarchy"));
        assert!(!page_shows(cx, "settings-theme-group-desktop"));
        toggle_follow(cx);
        assert!(cx.read(|cx| app.read(cx).settings.follow_system));
    }

    #[cfg(target_os = "linux")]
    #[gpui::test]
    fn a_disabled_switch_fades_its_thumb_with_its_track(cx: &mut TestAppContext) {
        fn painted_switch(cx: &mut VisualTestContext) -> (Background, Background) {
            assert!(page_shows(cx, "follow-system-switch"));
            let switch = cx
                .debug_bounds("follow-system-switch")
                .expect("the Follow system switch");
            cx.update(|window, _| {
                let scale = window.scale_factor();
                let device = px(1. / scale);
                let logical = |value: ScaledPixels| px(value.as_f32() / scale);
                let inside = |inner: Bounds<Pixels>, outer: Bounds<Pixels>| {
                    inner.left() >= outer.left() - device
                        && inner.top() >= outer.top() - device
                        && inner.right() <= outer.right() + device
                        && inner.bottom() <= outer.bottom() + device
                };
                let fills = window
                    .painted_quads()
                    .into_iter()
                    .filter(|quad| !quad.background.is_transparent())
                    .map(|quad| {
                        let drawn = Bounds::from_corners(
                            point(logical(quad.bounds.left()), logical(quad.bounds.top())),
                            point(logical(quad.bounds.right()), logical(quad.bounds.bottom())),
                        );
                        (drawn, quad.background)
                    })
                    .filter(|(drawn, _)| inside(*drawn, switch))
                    .collect::<Vec<_>>();
                let [(track, track_fill), (thumb, thumb_fill)] = fills[..] else {
                    panic!("the switch paints a track and a thumb: {fills:?}");
                };
                assert!(inside(thumb, track), "the thumb lies on the track");
                assert!(thumb.size.width < track.size.width);
                (track_fill, thumb_fill)
            })
        }

        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("current");
        std::fs::create_dir_all(root.join("theme")).unwrap();
        let colors = include_bytes!("../../app/tests/fixtures/omarchy/tokyo-night.toml");
        std::fs::write(root.join("theme/colors.toml"), colors).unwrap();
        std::fs::write(root.join("theme.name"), "tokyo-night\n").unwrap();
        cx.update(|cx| drop(appearance::omarchy::install(Some(root.clone()), cx)));
        let (app, cx) = open_app(cx);
        let select = |cx: &mut VisualTestContext, theme: ThemeSelection, follow_system: bool| {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.settings.theme = theme;
                    app.settings.follow_system = follow_system;
                    app.apply_appearance(window, cx);
                })
            });
            settle(cx);
            let painted = painted_switch(cx);
            let row = cx.read(|cx| app.read(cx).follow_system_row.borrow().clone().unwrap());
            (painted, (row.0, row.1))
        };
        let expected = |cx: &mut VisualTestContext, checked: bool, disabled: bool| {
            let p = cx.read(palette);
            let fill = |color: u32| {
                let fill = Background::from(Hsla::from(rgb(color)));
                if disabled { fill.opacity(0.5) } else { fill }
            };
            (
                fill(if checked { p.accent } else { p.border }),
                fill(if checked { p.accent_foreground } else { p.text }),
            )
        };

        let midnight = ThemeSelection::BuiltIn(ThemeChoice::Midnight);
        for on in [false, true] {
            let (painted, state) = select(cx, midnight, on);
            assert_eq!(state, (on, false), "Midnight leaves the switch enabled");
            assert_eq!(painted, expected(cx, on, false), "enabled, on: {on}");
        }

        let (painted, state) = select(cx, ThemeSelection::Omarchy, false);
        assert_eq!(
            state,
            (false, true),
            "the Omarchy theme disables the switch"
        );
        assert_eq!(
            cx.read(palette),
            cx.read(|cx| appearance::omarchy::card(cx).unwrap().palette),
            "the Omarchy theme applies its mapped palette"
        );
        assert_eq!(painted, expected(cx, false, true), "disabled");
    }

    fn painted_quads(cx: &mut VisualTestContext) -> Vec<Bounds<Pixels>> {
        cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .map(|quad| {
                    let b = quad.bounds;
                    Bounds::from_corners(
                        point(px(b.left().as_f32() / scale), px(b.top().as_f32() / scale)),
                        point(
                            px(b.right().as_f32() / scale),
                            px(b.bottom().as_f32() / scale),
                        ),
                    )
                })
                .collect()
        })
    }

    #[gpui::test]
    fn the_disabled_save_editor_keeps_its_shape(cx: &mut TestAppContext) {
        let (_, cx) = open_app(cx);
        let fills = |cx: &mut VisualTestContext, at: Bounds<Pixels>| {
            cx.update(|window, _| {
                let scale = window.scale_factor();
                let near = |device: gpui_kit::ScaledPixels, logical: Pixels| {
                    (device.as_f32() - logical.as_f32() * scale).abs() < 0.5
                };
                window
                    .painted_quads()
                    .into_iter()
                    .filter(|quad| {
                        !quad.background.is_transparent()
                            && near(quad.bounds.left(), at.left())
                            && near(quad.bounds.top(), at.top())
                            && near(quad.bounds.right(), at.right())
                            && near(quad.bounds.bottom(), at.bottom())
                    })
                    .map(|quad| quad.background)
                    .collect::<Vec<_>>()
            })
        };
        for theme in [ThemeChoice::Midnight, ThemeChoice::Daylight] {
            cx.update(|window, cx| theme.apply(Some(window), cx));
            assert!(page_shows(cx, "save-external-editor"), "{theme:?}");
            let editor = cx.debug_bounds("save-external-editor").unwrap();
            let field = cx.debug_bounds("settings-editor-field").unwrap();
            let save = cx.debug_bounds("save-default-branch").unwrap();
            let (editor_fills, save_fills) = (fills(cx, editor), fills(cx, save));
            assert!(
                editor.left() >= field.right() && editor.right() == save.right(),
                "{theme:?}: Save editor {editor:?} beside its field {field:?}, ending with Save {save:?}"
            );
            assert_eq!(editor.size.height, save.size.height, "{theme:?}");
            assert!(
                !save_fills.is_empty() && editor_fills == save_fills,
                "{theme:?}: Save editor paints {editor_fills:?}, Save {save_fills:?}"
            );
        }
    }

    fn switch_rows() -> Vec<(&'static str, &'static str, String, &'static str)> {
        #[cfg_attr(not(target_os = "linux"), expect(unused_mut))]
        let mut rows = vec![
            (
                "follow-system",
                FOLLOW_SYSTEM,
                "Braden in Light Mode; your selected dark palette in Dark Mode.".to_owned(),
                "follow-system-switch",
            ),
            (
                "settings-reopen-last",
                REOPEN_LAST,
                "Reopen the selected tab and retain up to eight saved repository tabs.".to_owned(),
                "settings-reopen-last-row",
            ),
            (
                "settings-project-pane",
                PROJECT_PANE,
                "Keep a pane on the far left to jump between known projects and sort them into groups."
                    .to_owned(),
                "settings-project-pane-row",
            ),
        ];
        #[cfg(target_os = "linux")]
        rows.push((
            "settings-system-code-font",
            "Use the desktop's monospace font",
            format!(
                "Code uses the bundled {}. Turn on to use fontconfig's monospace font when it is fixed-width.",
                gitturtle_ui::mono()
            ),
            "code-font-switch",
        ));
        rows
    }

    fn track_in(cx: &mut VisualTestContext, row: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        painted_quads(cx)
            .into_iter()
            .find(|quad| quad.size == size(px(36.), px(20.)) && row.contains(&quad.center()))
    }

    #[gpui::test]
    fn each_switch_row_says_its_setting_once(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        let code = cx.read(|cx| app.read(cx).settings.code_text_size);
        let rows = switch_rows();
        for interface in [13, 18] {
            for width in [461., 1480.] {
                let at = format!("{interface} pt at {width} px");
                cx.simulate_resize(size(px(width), px(9000.)));
                cx.update(|window, cx| {
                    app.update(cx, |app, cx| {
                        app.settings.interface_text_size = interface;
                        appearance::apply_text_sizes(interface, code, window, cx);
                        app.notify_settings_page(cx);
                        cx.notify();
                    })
                });
                settle(cx);
                SWITCHES.with(|switches| switches.borrow_mut().clear());
                written::forget();
                assert!(page_shows(cx, "follow-system-switch"), "{at}");
                let read = written::labels();
                assert!(
                    read.iter().any(|(_, label)| label
                        .as_deref()
                        .is_some_and(|label| label.starts_with("List density. "))),
                    "{at}: List density is read"
                );
                for (_, title, description, _) in &rows {
                    assert!(
                        !read.iter().any(|(_, label)| label
                            .as_deref()
                            .is_some_and(|label| label.contains(title)
                                || label.contains(description.as_str()))),
                        "{at}: {title}'s row is read apart from its switch: {read:?}"
                    );
                }
                let line = drawn(cx, "setting-title: List density".into())
                    .expect("List density's title")
                    .size
                    .height;
                for (id, title, description, row) in &rows {
                    let built = switch_built(id);
                    assert!(
                        built.as_ref().is_some_and(
                            |(name, built)| name.starts_with(title) && built == description
                        ),
                        "{at}: {id} is built {built:?}, not named by {title:?} and described \
                         by {description:?}"
                    );
                    for read in [format!("{title}. {description}"), description.clone()] {
                        assert!(
                            drawn(cx, format!("setting-description: {read}")).is_none(),
                            "{at}: {title}'s row reads {read:?} apart from its switch"
                        );
                    }
                    let drawn_title = drawn(cx, format!("setting-title: {title}"))
                        .unwrap_or_else(|| panic!("{at}: {title} is drawn"));
                    assert!(
                        drawn_title.right() <= px(width),
                        "{at}: {title} {drawn_title:?} runs past the window"
                    );
                    if *title == FOLLOW_SYSTEM {
                        assert_eq!(
                            drawn_title.size.height, line,
                            "{at}: {title} {drawn_title:?} takes one line"
                        );
                    }
                    let row = shown(cx, row).unwrap_or_else(|| panic!("{at}: {row}"));
                    let track = track_in(cx, row)
                        .unwrap_or_else(|| panic!("{at}: {title}'s row {row:?} draws its track"));
                    assert!(
                        drawn_title.right() <= track.left() && track.right() == row.right(),
                        "{at}: {title}'s track {track:?} does not end its row {row:?} after its \
                         title {drawn_title:?}"
                    );
                }
                for (id, title, description, _) in &rows {
                    let (name, _) = switch_built(id).expect("built");
                    let node = switch_node(cx, id, title, name, description);
                    assert_eq!(
                        (node.role(), node.label(), node.description()),
                        (
                            gpui::accesskit::Role::Switch,
                            Some(name),
                            Some(description.as_str())
                        ),
                        "{at}: {id}'s node"
                    );
                }
            }
        }
    }

    fn switch_node(
        cx: &mut VisualTestContext,
        id: &'static str,
        title: &'static str,
        name: &'static str,
        description: &str,
    ) -> gpui::accesskit::Node {
        let description = SharedString::from(description.to_owned());
        view_node(cx, move |window, cx| {
            use gpui::Element as _;
            let base = switch_row(id, title, name, description.clone(), &[], cx).base(window, cx);
            let element = RenderOnce::render(base, window, cx).into_element();
            let mut node =
                gpui::accesskit::Node::new(element.a11y_role().expect("the switch's role"));
            element.write_a11y_info(&mut node);
            node
        })
    }

    #[gpui::test]
    fn each_settings_row_centres_its_control_on_its_title_line(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        cx.update(|_, cx| cx.set_reduce_motion(true));
        let code = cx.read(|cx| app.read(cx).settings.code_text_size);
        let ring = cx.read(appearance::button_ring_room);
        let mut controls = vec![("List density", "settings-density-segments".to_owned(), 1.)];
        for setting in DisplaySetting::ALL {
            controls.push((setting.title(), format!("{}-segments", setting.key()), 1.));
        }
        controls.push((
            "Interface text size",
            "text-size-controls-interface".into(),
            1.,
        ));
        controls.push(("Code text size", "text-size-controls-code".into(), 1.));
        controls.push(("Graph lane spacing", "graph-spacing-controls".into(), 0.75));
        controls.push(("Your themes", "custom-themes-actions".into(), 1.));
        let switches = switch_rows();
        let slack = cx.update(|window, _| px(0.5 / window.scale_factor()));
        let mut failures = Vec::new();
        let mut wrapped = Vec::new();
        let mut checked = 0;
        for (interface, width) in [(13, 1480.), (18, 1480.), (13, 900.), (18, 900.)] {
            let at = format!("{interface} pt at {width} px");
            cx.simulate_resize(size(px(width), px(9000.)));
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.settings.interface_text_size = interface;
                    appearance::apply_text_sizes(interface, code, window, cx);
                    app.notify_settings_page(cx);
                    cx.notify();
                })
            });
            settle(cx);
            let detail_line = appearance::ui_text(11.) * 1.5;
            let line = drawn(cx, "setting-title: List density".into())
                .expect("List density's title")
                .size
                .height;
            let slot = cx.update(|window, _| title_line(window));
            assert_eq!(line, slot, "{at}: a title's line and its slot");
            let mut rows: Vec<(&str, Option<Bounds<Pixels>>, Pixels)> = controls
                .iter()
                .map(|(title, selector, room)| (*title, drawn(cx, selector.clone()), rem() * *room))
                .collect();
            for (_, title, _, row) in &switches {
                let row = drawn(cx, (*row).to_owned()).expect("the switch's row");
                rows.push((title, track_in(cx, row), ring));
            }
            for (title, control, room) in rows {
                let heading = drawn(cx, format!("setting-title: {title}"));
                let detail = drawn(cx, format!("setting-detail: {title}"));
                let (Some(control), Some(heading), Some(detail)) = (control, heading, detail)
                else {
                    failures.push(format!("{at}: {title}'s row is not drawn whole"));
                    continue;
                };
                if control.top() + slack >= detail.bottom() {
                    continue;
                }
                checked += 1;
                if detail.size.height > detail_line * 1.5 {
                    wrapped.push(format!("{title} at {at}"));
                }
                let centred = heading.top() + line / 2. - control.size.height / 2.;
                let lowest = heading.top() - (room - ring);
                let expected = centred.max(lowest);
                if (control.top() - expected).abs() > slack {
                    failures.push(format!(
                        "{at}: {title}'s control {:?} starts at {:?}, not {expected:?}, \
                         centred on its title's first line from {:?}, {line:?} tall, its \
                         description {:?} tall",
                        control.size,
                        control.top(),
                        heading.top(),
                        detail.size.height
                    ));
                }
            }
        }
        assert!(
            checked >= 2 * (controls.len() + switches.len()),
            "{checked} controls checked beside their text"
        );
        for title in [
            DisplaySetting::ReduceMotion.title(),
            DisplaySetting::IncreaseContrast.title(),
            REOPEN_LAST,
        ] {
            let beside = format!("{title} at 13 pt at 1480 px");
            assert!(
                wrapped.contains(&beside),
                "{title}'s description wraps beside its control at 13 pt in 1,480 px: \
                 {wrapped:?}"
            );
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    fn text_start_in(cx: &mut VisualTestContext, area: Bounds<Pixels>) -> Option<Pixels> {
        let mark = Background::from(text_mark());
        cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == mark)
                .map(|quad| {
                    let b = quad.bounds;
                    Bounds::from_corners(
                        point(px(b.left().as_f32() / scale), px(b.top().as_f32() / scale)),
                        point(
                            px(b.right().as_f32() / scale),
                            px(b.bottom().as_f32() / scale),
                        ),
                    )
                })
                .filter(|run| area.contains(&run.center()))
                .map(|run| run.left())
                .reduce(Pixels::min)
        })
    }

    fn ring_around(cx: &mut VisualTestContext, control: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        cx.update(|window, cx| {
            let scale = window.scale_factor();
            let setting = gpui_kit::component::Theme::global(cx).button_focus_ring;
            let footprint = control.dilate(setting.gap + setting.width);
            window.painted_quads().into_iter().find_map(|quad| {
                let b = quad.bounds;
                let drawn = Bounds::from_corners(
                    point(px(b.left().as_f32() / scale), px(b.top().as_f32() / scale)),
                    point(
                        px(b.right().as_f32() / scale),
                        px(b.bottom().as_f32() / scale),
                    ),
                );
                let near = [
                    (drawn.left(), footprint.left()),
                    (drawn.top(), footprint.top()),
                    (drawn.right(), footprint.right()),
                    (drawn.bottom(), footprint.bottom()),
                ]
                .into_iter()
                .all(|(edge, expected)| (edge - expected).abs() <= px(1. / scale));
                (near && quad.border_widths.top.as_f32() == setting.width.as_f32() * scale)
                    .then_some(drawn)
            })
        })
    }

    #[gpui::test]
    fn a_centred_control_keeps_its_focus_ring_inside_its_row(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        cx.update(|_, cx| cx.set_reduce_motion(true));
        let code = cx.read(|cx| app.read(cx).settings.code_text_size);
        let focus = |cx: &mut VisualTestContext, id: ElementId| {
            let handle = cx.update(|_, cx| app.update(cx, |app, cx| app.page_focus(id, cx)));
            cx.update(|window, cx| window.focus(&handle, cx));
            settle(cx);
        };
        let mut segments: Vec<(String, String, ElementId)> = vec![(
            "settings-density-0".into(),
            "settings-density-row".into(),
            ("settings-density", 0usize).into(),
        )];
        for setting in DisplaySetting::ALL {
            segments.push((
                format!("{}-0", setting.key()),
                format!("{}-row", setting.key()),
                (setting.key(), 0usize).into(),
            ));
        }
        for interface in [13, 18] {
            cx.simulate_resize(size(px(1480.), px(9000.)));
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.settings.interface_text_size = interface;
                    appearance::apply_text_sizes(interface, code, window, cx);
                    app.notify_settings_page(cx);
                    cx.notify();
                })
            });
            settle(cx);
            for (segment, row, id) in &segments {
                focus(cx, id.clone());
                let control = drawn(cx, segment.clone()).expect("the segment");
                let row = drawn(cx, row.clone()).expect("the segment's row");
                let ring = ring_around(cx, control)
                    .unwrap_or_else(|| panic!("{interface} pt: {segment} draws its ring"));
                assert!(
                    ring.top() >= row.top() + px(1.) && ring.bottom() <= row.bottom(),
                    "{interface} pt: {segment}'s ring {ring:?} leaves its row {row:?}"
                );
            }
            let room = cx.read(appearance::button_ring_room);
            for (id, title, _, row) in switch_rows() {
                focus(cx, id.into());
                let row = drawn(cx, row.to_owned()).expect("the switch's row");
                let track = track_in(cx, row).expect("the track");
                let ring = ring_around(cx, track)
                    .unwrap_or_else(|| panic!("{interface} pt: {title}'s switch draws its ring"));
                let top = if interface == 18 {
                    row.top()
                } else {
                    row.top() - room
                };
                assert!(
                    ring.top() >= top && ring.bottom() <= row.bottom(),
                    "{interface} pt: {title}'s ring {ring:?} leaves its row {row:?}"
                );
            }
        }
    }

    #[gpui::test]
    fn the_your_themes_header_wraps_its_actions_below_its_text(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        cx.update(|_, cx| cx.set_reduce_motion(true));
        let code = cx.read(|cx| app.read(cx).settings.code_text_size);
        let ring = cx.read(appearance::button_ring_room);
        let slack = cx.update(|window, _| px(0.5 / window.scale_factor()));
        let rows: [(_, _, _, fn() -> Pixels); 3] = [
            (
                "Your themes",
                "custom-themes-actions",
                "custom-themes-header",
                || appearance::ui_size(LABEL_INSET),
            ),
            (
                "Interface text size",
                "text-size-controls-interface",
                "text-size-row-interface",
                || rem() * 0.5,
            ),
            (
                "Code text size",
                "text-size-controls-code",
                "text-size-row-code",
                || rem() * 0.5,
            ),
        ];
        let mut wrapped = Vec::new();
        let mut failures = Vec::new();
        for (interface, width, height) in [
            (13, 410., 490.),
            (13, 461., 490.),
            (18, 461., 490.),
            (13, 1480., 973.),
            (18, 1480., 973.),
        ] {
            let at = format!("{interface} pt at {width} × {height}");
            cx.simulate_resize(size(px(width), px(height)));
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.settings.interface_text_size = interface;
                    appearance::apply_text_sizes(interface, code, window, cx);
                    app.notify_settings_page(cx);
                    cx.notify();
                })
            });
            settle(cx);
            let gap = rem() * 0.75;
            let line = cx.update(|window, _| title_line(window));
            for (title, control, row, lead) in rows {
                let inset = cx.update(|window, _| window.pixel_snap(lead()));
                let (Some(heading), Some(detail), Some(control), Some(row)) = (
                    drawn(cx, format!("setting-title: {title}")),
                    drawn(cx, format!("setting-detail: {title}")),
                    drawn(cx, control.to_owned()),
                    drawn(cx, row.to_owned()),
                ) else {
                    failures.push(format!("{at}: {title}'s row is not drawn whole"));
                    continue;
                };
                let text = detail.size.width;
                if text + slack < appearance::ui_size(180.) && (text - row.size.width).abs() > slack
                {
                    failures.push(format!(
                        "{at}: {title}'s text is {text:?} wide in a {:?} row",
                        row.size.width
                    ));
                }
                if control.top() + slack < detail.bottom() {
                    let expected =
                        heading.top() + beside_title(line, control.size.height, rem() - ring);
                    if control.left() + slack < detail.right() + gap
                        || (control.top() - expected).abs() > slack
                    {
                        failures.push(format!(
                            "{at}: {title}'s control {control:?} beside its text {detail:?} \
                             does not start at {expected:?}, centred on its title's line"
                        ));
                    }
                    continue;
                }
                wrapped.push(format!("{title} at {at}"));
                let edge = heading.left() - inset;
                if (control.left() - edge).abs() > slack
                    || (control.top() - detail.bottom() - gap).abs() > slack
                    || (text - row.size.width).abs() > slack
                    || (control.bottom() - row.bottom()).abs() > slack
                {
                    failures.push(format!(
                        "{at}: {title}'s control {control:?} on its own line does not start \
                         at {edge:?}, by its title's left edge {:?}, {gap:?} below its \
                         description {detail:?}, ending its row {row:?}",
                        heading.left()
                    ));
                }
            }
            if width > 1000. {
                continue;
            }
            for action in ["custom-themes-new", "custom-themes-import"] {
                cx.simulate_keystrokes("f13");
                settle(cx);
                let focus = cx.update(|_, cx| app.update(cx, |app, cx| app.page_focus(action, cx)));
                cx.update(|window, cx| window.focus(&focus, cx));
                settle(cx);
                let (Some(button), Some(card), Some(view)) = (
                    drawn(cx, action.to_owned()),
                    drawn(cx, "custom-themes-card".to_owned()),
                    drawn(cx, "settings-scroll".to_owned()),
                ) else {
                    failures.push(format!("{at}: {action} is not drawn"));
                    continue;
                };
                let Some(drawn_ring) = ring_around(cx, button) else {
                    failures.push(format!("{at}: {action} draws no ring"));
                    continue;
                };
                let inside = |outer: Bounds<Pixels>| {
                    drawn_ring.left() + slack >= outer.left()
                        && drawn_ring.top() + slack >= outer.top()
                        && drawn_ring.right() <= outer.right() + slack
                        && drawn_ring.bottom() <= outer.bottom() + slack
                };
                if !inside(card) || !inside(view) {
                    failures.push(format!(
                        "{at}: {action}'s ring {drawn_ring:?} leaves the card {card:?} or the \
                         page's view {view:?}"
                    ));
                }
            }
        }
        for (size, width) in [(13, 410), (18, 461)] {
            let header = format!("Your themes at {size} pt at {width} × 490");
            assert!(
                wrapped.contains(&header),
                "the header wraps at {size} pt in {width} px: {wrapped:?}"
            );
        }
        assert!(
            wrapped.contains(&"Interface text size at 18 pt at 461 × 490".to_owned()),
            "the interface text size's controls wrap at 18 pt in 461 px: {wrapped:?}"
        );
        assert!(
            !wrapped.iter().any(|row| row.contains("1480")),
            "every control stays beside its text at 1,480 px: {wrapped:?}"
        );
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[gpui::test]
    fn new_theme_stands_its_icon_on_the_titles_edge_where_the_actions_wrap(
        cx: &mut TestAppContext,
    ) {
        let (app, cx) = open_styled_app(cx, |root| root.text_bg(text_mark()));
        let label_in = text_start_in;
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            ThemeChoice::Midnight.apply(Some(window), cx);
        });
        let code = cx.read(|cx| app.read(cx).settings.code_text_size);
        let room = cx.read(appearance::button_ring_room);
        let new_theme =
            cx.update(|_, cx| app.update(cx, |app, cx| app.page_focus("custom-themes-new", cx)));
        let (scale, slack) = cx.update(|window, _| {
            let scale = window.scale_factor();
            (scale, px(0.5 / scale))
        });
        let fills_at = |cx: &mut VisualTestContext, at: Bounds<Pixels>| {
            cx.update(|window, _| {
                let near =
                    |a: ScaledPixels, b: Pixels| (a.as_f32() / scale - f32::from(b)).abs() <= 0.5;
                window
                    .painted_quads()
                    .into_iter()
                    .filter(|quad| {
                        !quad.background.is_transparent()
                            && near(quad.bounds.left(), at.left())
                            && near(quad.bounds.top(), at.top())
                            && near(quad.bounds.right(), at.right())
                            && near(quad.bounds.bottom(), at.bottom())
                    })
                    .count()
            })
        };
        let mut wrapped = Vec::new();
        let mut failures = Vec::new();
        for (interface, width, height) in [
            (13, 461., 490.),
            (18, 461., 490.),
            (13, 410., 490.),
            (13, 1480., 973.),
            (18, 1480., 973.),
        ] {
            let at = format!("{interface} pt at {width} × {height}");
            cx.simulate_resize(size(px(width), px(height)));
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.settings.interface_text_size = interface;
                    appearance::apply_text_sizes(interface, code, window, cx);
                    app.notify_settings_page(cx);
                    cx.notify();
                });
                window.blur(cx);
            });
            cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
            settle(cx);
            let inset = cx.update(|window, _| window.pixel_snap(appearance::ui_size(LABEL_INSET)));
            let (Some(title), Some(detail), Some(header), Some(actions), Some(new), Some(import)) = (
                drawn(cx, "setting-title: Your themes".to_owned()),
                drawn(cx, "setting-detail: Your themes".to_owned()),
                drawn(cx, "custom-themes-header".to_owned()),
                drawn(cx, "custom-themes-actions".to_owned()),
                drawn(cx, "custom-themes-new".to_owned()),
                drawn(cx, "custom-themes-import".to_owned()),
            ) else {
                failures.push(format!("{at}: Your themes' header is not drawn whole"));
                continue;
            };
            if actions.top() + slack < detail.bottom() {
                let line = cx.update(|window, _| title_line(window));
                let top = title.top() + beside_title(line, actions.size.height, rem() - room);
                if (actions.left() - detail.right() - rem() * 0.75).abs() > slack
                    || (actions.right() - header.right()).abs() > slack
                    || (actions.top() - top).abs() > slack
                    || (new.left() - actions.left()).abs() > slack
                {
                    failures.push(format!(
                        "{at}: beside the text {detail:?} the actions {actions:?} moved from \
                         0.75 rem past it, ending the header {header:?}, at {top:?}"
                    ));
                }
                continue;
            }
            wrapped.push(format!("{interface} pt at {width}"));
            if (new.left() - (title.left() - inset)).abs() > slack
                || (import.left() - new.right() - rem() * 0.5).abs() > slack
            {
                failures.push(format!(
                    "{at}: wrapped, New theme… {new:?} does not stand its frame {inset:?} \
                     before the title's edge {:?}, or Import… {import:?} is not 0.5 rem after \
                     it",
                    title.left()
                ));
            }
            cx.update(|window, cx| {
                window.focus(&new_theme, cx);
                window.focus_prev(cx);
            });
            settle(cx);
            cx.simulate_keystrokes("tab");
            settle(cx);
            if !cx.update(|window, _| new_theme.is_focused(window)) {
                failures.push(format!("{at}: Tab does not reach New theme…"));
                continue;
            }
            let (Some(new), Some(card), Some(view)) = (
                drawn(cx, "custom-themes-new".to_owned()),
                drawn(cx, "custom-themes-card".to_owned()),
                drawn(cx, "settings-scroll".to_owned()),
            ) else {
                failures.push(format!("{at}: focused, New theme… is not drawn"));
                continue;
            };
            let (Some(title), Some(label)) = (
                drawn(cx, "setting-title: Your themes".to_owned()),
                label_in(cx, new),
            ) else {
                failures.push(format!("{at}: in view, New theme… {new:?} draws no label"));
                continue;
            };
            let icon = cx.update(|window, _| {
                label
                    - window.pixel_snap(appearance::ui_size(6.))
                    - window.pixel_snap(appearance::ui_size(16.))
            });
            if (icon - title.left()).abs() > slack {
                failures.push(format!(
                    "{at}: wrapped, New theme… draws its label at {label:?}, its icon at \
                     {icon:?}, not on the title's edge {:?}",
                    title.left()
                ));
            }
            let Some(ring) = ring_around(cx, new) else {
                failures.push(format!("{at}: focused by Tab, New theme… draws no ring"));
                continue;
            };
            let within = |outer: Bounds<Pixels>| {
                ring.left() + slack >= outer.left()
                    && ring.top() + slack >= outer.top()
                    && ring.right() <= outer.right() + slack
                    && ring.bottom() <= outer.bottom() + slack
            };
            let border = Bounds::from_corners(
                card.origin + point(px(1.), px(1.)),
                card.bottom_right() - point(px(1.), px(1.)),
            );
            if !within(border) || !within(view) {
                failures.push(format!(
                    "{at}: New theme…'s ring {ring:?} leaves the card's border {border:?} or \
                     the page's view {view:?}"
                ));
            }
            cx.update(|window, cx| window.blur(cx));
            settle(cx);
            if fills_at(cx, new) != 0 {
                failures.push(format!("{at}: New theme… paints a fill at rest"));
            }
            cx.simulate_mouse_move(new.center(), None, Modifiers::default());
            settle(cx);
            if fills_at(cx, new) == 0 || new.left() + slack < border.left() {
                failures.push(format!(
                    "{at}: hovered, New theme… {new:?} paints no fill, or one past the card's \
                     border {border:?}"
                ));
            }
        }
        for required in ["18 pt at 461", "13 pt at 410"] {
            assert!(
                wrapped.iter().any(|layout| layout == required),
                "the actions wrap at {required} px: {wrapped:?}"
            );
        }
        assert!(
            !wrapped.iter().any(|layout| layout.ends_with("1480")),
            "the actions stay beside the text at 1,480 px: {wrapped:?}"
        );
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[gpui::test]
    fn a_switch_row_answers_the_pointer_as_its_switch(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        cx.update(|window, cx| ThemeChoice::Midnight.apply(Some(window), cx));
        let reopen = |cx: &mut VisualTestContext| cx.read(|cx| app.read(cx).settings.reopen_last);
        let away = |cx: &mut VisualTestContext| {
            cx.simulate_mouse_move(point(px(4.), px(4.)), None, Modifiers::default());
            settle(cx);
        };
        settle(cx);
        let row = shown(cx, "settings-reopen-last-row").expect("the row");
        let before = reopen(cx);
        for part in [
            format!("setting-title: {REOPEN_LAST}"),
            format!("setting-detail: {REOPEN_LAST}"),
        ] {
            let at = drawn(cx, part.clone()).expect("the title");
            let was = reopen(cx);
            cx.simulate_click(at.center(), Modifiers::default());
            settle(cx);
            assert_eq!(reopen(cx), !was, "a press on {part} toggles the switch");
            away(cx);
        }
        assert_eq!(reopen(cx), before);
        if reopen(cx) {
            let title = drawn(cx, format!("setting-title: {REOPEN_LAST}")).expect("the title");
            cx.simulate_click(title.center(), Modifiers::default());
            away(cx);
        }
        assert!(!reopen(cx), "Restore repository tabs is off");
        let fill = |cx: &mut VisualTestContext, track: Bounds<Pixels>| {
            cx.update(|window, _| {
                let scale = window.scale_factor();
                window
                    .painted_quads()
                    .into_iter()
                    .find(|quad| {
                        let b = quad.bounds;
                        (b.left().as_f32() / scale - f32::from(track.left())).abs() < 0.01
                            && (b.top().as_f32() / scale - f32::from(track.top())).abs() < 0.01
                            && (b.size.width.as_f32() / scale - 36.).abs() < 0.01
                    })
                    .map(|quad| quad.background)
            })
        };
        let track = track_in(cx, row).expect("the track");
        let resting = fill(cx, track);
        let title = drawn(cx, format!("setting-title: {REOPEN_LAST}")).expect("the title");
        cx.simulate_mouse_move(title.center(), None, Modifiers::default());
        settle(cx);
        let hovered = fill(cx, track);
        let lift = Background::from(Hsla::from(rgb(cx.read(palette).switch_hover())));
        assert_eq!(hovered, Some(lift), "the hovered title lifts the track");
        assert_ne!(resting, hovered);
        away(cx);
    }

    #[cfg(target_os = "linux")]
    #[gpui::test]
    fn a_locked_follow_system_row_toggles_nothing(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("current");
        std::fs::create_dir_all(root.join("theme")).unwrap();
        let colors = include_bytes!("../../app/tests/fixtures/omarchy/tokyo-night.toml");
        std::fs::write(root.join("theme/colors.toml"), colors).unwrap();
        std::fs::write(root.join("theme.name"), "tokyo-night\n").unwrap();
        cx.update(|cx| drop(appearance::omarchy::install(Some(root.clone()), cx)));
        let (app, cx) = open_app(cx);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.follow_system = false;
                app.settings.theme = ThemeSelection::Omarchy;
                app.apply_appearance(window, cx);
            })
        });
        settle(cx);
        assert!(page_shows(cx, "follow-system-switch"));
        let title = drawn(cx, format!("setting-title: {FOLLOW_SYSTEM}")).expect("the title");
        cx.simulate_click(title.center(), Modifiers::default());
        settle(cx);
        assert!(
            !cx.read(|cx| app.read(cx).settings.follow_system),
            "the locked row turned Follow system on"
        );
    }

    #[gpui::test]
    fn the_default_branch_field_is_named_by_its_title(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        assert!(page_shows(cx, "save-default-branch"));
        let field = cx.read(|cx| app.read(cx).settings_ui.as_ref().unwrap().branch.clone());
        written::forget();
        assert!(page_shows(cx, "save-default-branch"));
        let read: Vec<_> = written::labels()
            .into_iter()
            .filter_map(|(_, label)| label)
            .filter(|label| label.contains("new repository"))
            .collect();
        assert_eq!(
            read,
            ["Used when creating a new repository."],
            "the row's text reads its description alone"
        );
        let label = input_node(cx, &field).label().map(str::to_owned);
        assert_eq!(label.as_deref(), Some("Default branch"));
    }

    #[cfg(target_os = "linux")]
    #[gpui::test]
    fn a_locked_follow_system_dims_its_title(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("current");
        std::fs::create_dir_all(root.join("theme")).unwrap();
        let colors = include_bytes!("../../app/tests/fixtures/omarchy/tokyo-night.toml");
        std::fs::write(root.join("theme/colors.toml"), colors).unwrap();
        std::fs::write(root.join("theme.name"), "tokyo-night\n").unwrap();
        cx.update(|cx| drop(appearance::omarchy::install(Some(root.clone()), cx)));
        let (app, cx) = open_app(cx);
        settle(cx);
        let key = format!("setting-title: {FOLLOW_SYSTEM}");
        let choose = |cx: &mut VisualTestContext, theme: ThemeSelection| {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.settings.theme = theme;
                    app.apply_appearance(window, cx);
                })
            });
            settle(cx);
            assert!(page_shows(cx, "follow-system-switch"));
            cx.read(|cx| {
                (
                    app.read(cx).follows_desktop_theme(cx),
                    appearance::drawn_color(&key),
                    gpui_kit::component::switch::disabled_label_color(cx),
                )
            })
        };
        let (locked, color, dim) = choose(cx, ThemeSelection::Omarchy);
        assert!(locked, "the Omarchy theme locks Follow system");
        assert_eq!(color, Some(dim), "the locked switch's title is dimmed");
        let (locked, color, dim) = choose(cx, ThemeSelection::BuiltIn(ThemeChoice::Midnight));
        assert!(!locked, "Midnight releases Follow system");
        assert!(
            color.is_some_and(|color| color != dim),
            "the released switch's title is not dimmed: {color:?}"
        );
    }

    #[gpui::test]
    fn tab_keeps_every_settings_control_in_view(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        assert_tab_keeps_controls_in_view(&app, cx, 30);
    }

    fn assert_tab_keeps_controls_in_view(
        app: &Entity<TestSettingsHost>,
        cx: &mut VisualTestContext,
        controls: usize,
    ) {
        cx.simulate_resize(size(px(1000.), px(680.)));
        settle(cx);
        let page = cx.read(|cx| app.read(cx).theme_editor.page().clone());
        let room = cx.read(appearance::button_ring_room);
        let step = |cx: &mut VisualTestContext, key: &str| -> Option<FocusHandle> {
            page.take_painted();
            cx.simulate_keystrokes(key);
            draw(cx);
            let (focused, on_page) = cx.update(|window, cx| {
                let on_page = window
                    .context_stack()
                    .iter()
                    .any(|context| context.contains(theme_editor::SETTINGS_CONTEXT));
                (window.focused(cx).expect("{key} keeps focus"), on_page)
            });
            if !on_page {
                return None;
            }
            let frames = page.take_painted();
            assert!(!frames.is_empty(), "{key} paints the page");
            let slack = px(0.01);
            for (index, frame) in frames.iter().enumerate() {
                let ring = frame
                    .control
                    .unwrap_or_else(|| {
                        panic!("frame {index} after {key} draws the focused control")
                    })
                    .dilate(room);
                assert!(
                    ring.top() + slack >= frame.viewport.top()
                        && ring.bottom() <= frame.viewport.bottom() + slack,
                    "frame {index} after {key} paints the focused control with its ring, \
                     {ring:?}, outside the page, {:?}",
                    frame.viewport
                );
            }
            Some(focused)
        };
        cx.update(|window, cx| window.focus_next(cx));
        settle(cx);
        let mut order: Vec<FocusHandle> = Vec::new();
        let mut deepest = px(0.);
        for _ in 0..200 {
            let Some(focused) = step(cx, "tab") else {
                continue;
            };
            if order.first() == Some(&focused) {
                break;
            }
            order.push(focused);
            deepest = deepest.min(page.scroll().offset().y);
        }
        assert!(
            order.len() >= controls,
            "Tab reached {} Settings controls",
            order.len()
        );
        let viewport = page.scroll().bounds().size.height;
        assert!(
            deepest < -viewport,
            "Tab scrolled the page past its first screen ({deepest:?}, {viewport:?} tall)"
        );
        let mut back: Vec<FocusHandle> = Vec::new();
        let mut highest = deepest;
        for _ in 0..200 {
            if let Some(focused) = step(cx, "shift-tab") {
                if back.first() == Some(&focused) {
                    break;
                }
                back.push(focused);
                highest = highest.max(page.scroll().offset().y);
            }
        }
        back.reverse();
        assert_eq!(back, order, "Shift-Tab walks the same controls back");
        assert!(
            highest > -viewport,
            "Shift-Tab scrolled back to the page's first screen ({highest:?})"
        );
    }

    #[cfg(target_os = "linux")]
    fn omarchy_captions_fit(cx: &mut VisualTestContext, app: &Entity<TestSettingsHost>) {
        let omarchy = ThemeSelection::Omarchy;
        cx.simulate_resize(size(px(1400.), px(2400.)));
        settle(cx);
        let body = miniature(cx, app, omarchy);
        let width = |cx: &mut VisualTestContext, text: &str, size: f32| {
            cx.update(|window, _| {
                let run = TextRun {
                    len: text.len(),
                    font: window.text_style().font(),
                    color: gpui::black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let size = appearance::ui_text(size);
                window
                    .text_system()
                    .shape_line(text.to_owned().into(), size, &[run], None)
                    .width()
            })
        };
        let description = drawn(cx, format!("theme-description-{body}")).expect("a description");
        let descriptions = appearance::omarchy::every_description("Catppuccin Latte");
        assert!(descriptions.contains(&"Reading your theme…".to_owned()));
        for shown in descriptions {
            assert!(
                width(cx, &shown, 10.) <= description.size.width,
                "{shown:?} fits {description:?}"
            );
        }
        let name = drawn(cx, format!("theme-name-{body}")).expect("a name");
        let tag = drawn(cx, format!("theme-tag-{body}")).expect("the Unavailable tag");
        assert!(width(cx, "Omarchy", 12.) <= name.size.width, "{name:?}");
        assert!(width(cx, "Unavailable", 10.) <= tag.size.width, "{tag:?}");
        assert!(name.right() <= tag.left());
        cx.simulate_resize(size(px(1440.), px(2400.)));
        settle(cx);
    }

    #[cfg(target_os = "linux")]
    #[gpui::test]
    fn tab_and_shift_tab_leave_follow_system_once_omarchy_disables_it(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("current");
        std::fs::create_dir_all(root.join("theme")).unwrap();
        let colors = include_bytes!("../../app/tests/fixtures/omarchy/tokyo-night.toml");
        std::fs::write(root.join("theme/colors.toml"), colors).unwrap();
        std::fs::write(root.join("theme.name"), "tokyo-night\n").unwrap();
        cx.update(|cx| drop(appearance::omarchy::install(Some(root.clone()), cx)));
        let (app, cx) = open_app(cx);
        settle(cx);
        let focused = |cx: &mut VisualTestContext| cx.update(|window, cx| window.focused(cx));
        let press = |cx: &mut VisualTestContext, keys: &str| {
            cx.simulate_keystrokes(keys);
            settle(cx);
            focused(cx).expect("a focused control")
        };
        let locked = |cx: &mut VisualTestContext| {
            page_shows(cx, "follow-system-switch");
            cx.read(|cx| app.read(cx).follow_system_row.borrow().clone().unwrap().1)
        };

        let switch = shown(cx, "follow-system-switch").expect("the Follow system switch");
        cx.simulate_click(switch.center(), Modifiers::default());
        settle(cx);
        let switch = focused(cx).expect("the clicked Switch holds focus");
        assert!(!locked(cx));
        let previous = press(cx, "shift-tab");
        assert_ne!(previous, switch);
        assert_eq!(press(cx, "tab"), switch);
        let next = press(cx, "tab");
        assert!(next != switch && next != previous);
        assert_eq!(press(cx, "shift-tab"), switch);

        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.choose_theme(ThemeSelection::Omarchy, window, cx)
            })
        });
        settle(cx);
        assert!(locked(cx), "Omarchy disables Follow system");
        assert_eq!(
            focused(cx),
            Some(switch.clone()),
            "the disabled Switch keeps focus until the keyboard moves it"
        );
        assert_eq!(press(cx, "tab"), next, "Tab leaves the disabled Switch");
        assert_eq!(
            press(cx, "shift-tab"),
            previous,
            "Shift+Tab passes over the disabled Switch"
        );

        cx.update(|window, cx| window.focus(&switch, cx));
        settle(cx);
        assert!(locked(cx));
        assert_eq!(
            press(cx, "shift-tab"),
            previous,
            "Shift+Tab leaves the disabled Switch"
        );
        assert_eq!(
            press(cx, "tab"),
            next,
            "Tab passes over the disabled Switch"
        );
    }

    #[cfg(target_os = "linux")]
    #[gpui::test]
    fn a_long_omarchy_caption_takes_a_second_line(cx: &mut TestAppContext) {
        #[derive(Debug)]
        struct Layout {
            card: Bounds<Pixels>,
            light: Pixels,
            caption: Bounds<Pixels>,
            description: Bounds<Pixels>,
            place: Bounds<Pixels>,
            rows: Vec<Bounds<Pixels>>,
        }
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("current");
        std::fs::create_dir_all(root.join("theme")).unwrap();
        let colors = include_bytes!("../../app/tests/fixtures/omarchy/tokyo-night.toml");
        std::fs::write(root.join("theme/colors.toml"), colors).unwrap();
        std::fs::write(root.join("theme.name"), "tokyo-night\n").unwrap();
        cx.update(|cx| drop(appearance::omarchy::install(Some(root.clone()), cx)));
        let (app, cx) = open_app(cx);
        let omarchy = ThemeSelection::Omarchy;
        let body = miniature(cx, &app, omarchy);
        let nord = ThemeSelection::BuiltIn(ThemeChoice::Nord);
        let nord_body = miniature(cx, &app, nord);
        let long = "aurora-borealis-over-the-northern-fjords-at-midnight-in-deep-win";
        let long_title = "Aurora Borealis Over The Northern Fjords At Midnight In Deep Win";
        assert_eq!(long_title.len(), 64);
        let show = |cx: &mut VisualTestContext, name: &str, title: &str, broken: bool| {
            let body = |cx: &mut VisualTestContext| {
                cx.read(|cx| app.read(cx).theme_card_body(omarchy).clone())
            };
            let described = |cx: &mut VisualTestContext| {
                let body = body(cx);
                cx.read(|cx| {
                    body.read(cx)
                        .key
                        .as_ref()
                        .map(|key| key.description.to_string())
                })
            };
            let landed = |cx: &mut VisualTestContext, description: String| {
                for _ in 0..500 {
                    cx.update(|_, cx| appearance::omarchy::refresh(cx));
                    settle(cx);
                    cx.executor()
                        .advance_clock(appearance::omarchy::QUIET_PERIOD);
                    settle(cx);
                    if described(cx).as_ref() == Some(&description) {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                panic!("the card never showed {description:?}");
            };
            std::fs::write(root.join("theme/colors.toml"), colors).unwrap();
            std::fs::write(root.join("theme.name"), name).unwrap();
            landed(cx, format!("Follows {title}"));
            if broken {
                std::fs::write(
                    root.join("theme/colors.toml"),
                    "[colors]\nbackground = \"#000000\"\n",
                )
                .unwrap();
                landed(cx, format!("Keeping {title}"));
            }
            let body = body(cx);
            cx.read(|cx| {
                let body = body.read(cx);
                let description = body.key.as_ref().unwrap().description.to_string();
                (description, body.drawn_description())
            })
        };
        let layout = |cx: &mut VisualTestContext,
                      card: String,
                      miniature: EntityId,
                      selection: ThemeSelection| {
            let bounds = |cx: &mut VisualTestContext, selector: String| {
                drawn(cx, selector.clone()).unwrap_or_else(|| panic!("{selector} is drawn"))
            };
            Layout {
                card: bounds(cx, card),
                light: bounds(cx, "settings-theme-group-light".into()).top(),
                caption: bounds(cx, format!("theme-caption-{miniature}")),
                description: bounds(cx, format!("theme-description-{miniature}")),
                place: bounds(cx, format!("theme-miniature-{miniature}")),
                rows: cx.read(|cx| {
                    app.read(cx)
                        .theme_preview_body(selection)
                        .read(cx)
                        .painted_rows()
                }),
            }
        };
        let omarchy_layout =
            |cx: &mut VisualTestContext| layout(cx, "settings-theme-omarchy".into(), body, omarchy);
        let nord_layout = |cx: &mut VisualTestContext| {
            let card = format!("settings-theme-{}", ThemeChoice::Nord as usize);
            layout(cx, card, nord_body, nord)
        };
        let needed = |cx: &mut VisualTestContext, text: &str, width: Pixels| {
            cx.update(|window, cx| {
                let slots = app.read(cx).picker_cards.0.borrow();
                let slot = slots
                    .iter()
                    .find(|slot| slot.miniature.entity_id() == body)
                    .expect("the Omarchy card has a slot");
                let mut style = slot.text.clone();
                style.font_weight = FontWeight::NORMAL;
                let run = TextRun {
                    len: text.len(),
                    font: style.font(),
                    color: gpui::black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                window
                    .text_system()
                    .shape_text(
                        text.to_owned().into(),
                        appearance::ui_text(10.),
                        &[run],
                        Some(width),
                        None,
                    )
                    .unwrap()
                    .iter()
                    .map(|line| line.wrap_boundaries().len() + 1)
                    .sum::<usize>()
            })
        };
        let whole = |layout: &Layout| {
            for row in &layout.rows {
                assert!(
                    layout.place.top() <= row.top()
                        && row.bottom() <= layout.place.bottom()
                        && row.bottom() <= layout.caption.top()
                        && layout.card.left() <= row.left()
                        && row.right() <= layout.card.right(),
                    "{row:?} is whole in {layout:?}"
                );
            }
        };
        let vertical = |layout: &Layout| {
            let top = layout.card.top();
            let at = |part: &Bounds<Pixels>| {
                [part.top() - top, part.size.height]
                    .map(|length| (f32::from(length) * 100.).round() as i32)
            };
            (
                at(&layout.card),
                [layout.caption, layout.description, layout.place].map(|part| at(&part)),
                layout.rows.iter().map(at).collect::<Vec<_>>(),
            )
        };
        let line = f32::from(appearance::ui_text(10.)) * 1.3;
        for broken in [false, true] {
            for width in [1400., 1000.] {
                cx.simulate_resize(size(px(width), px(2400.)));
                settle(cx);
                let short = show(cx, "tokyo-night", "Tokyo Night", broken);
                let one = omarchy_layout(cx);
                let wrapped = show(cx, long, long_title, broken);
                let two = omarchy_layout(cx);
                let at = format!("{} at {width} px", if broken { "kept" } else { "read" });
                let verb = if broken { "Keeping" } else { "Follows" };
                assert_eq!(short.0, format!("{verb} Tokyo Night"), "{at}");
                assert_eq!(wrapped.0, format!("{verb} {long_title}"), "{at}");
                for ((text, lines_drawn), layout) in [(&short, &one), (&wrapped, &two)] {
                    let lines = lines_drawn.lines().count();
                    let height = f32::from(layout.description.size.height);
                    let needed = needed(cx, text, layout.description.size.width);
                    assert!((1..=2).contains(&lines), "{at}: {lines_drawn:?}");
                    assert!(
                        (height - line * lines as f32).abs() < 0.01,
                        "{at}: {layout:?}"
                    );
                    if needed <= 2 {
                        assert_eq!(lines, needed, "{at}: {lines_drawn:?}");
                        assert_eq!(lines_drawn.replace('\n', ""), *text, "{at}: nothing is cut");
                    } else {
                        assert_eq!(lines, 2, "{at}: {lines_drawn:?}");
                        let kept = lines_drawn.replace('\n', "");
                        let kept = kept.strip_suffix('…').expect("an ellipsis ends the cut");
                        assert!(text.starts_with(kept), "{at}: {lines_drawn:?}");
                    }
                }
                assert_eq!(short.1.lines().count(), 1, "{at}");
                assert_eq!(wrapped.1.lines().count(), 2, "{at}");
                assert_eq!(
                    wrapped.1.ends_with('…'),
                    width == 1400.,
                    "{at}: {:?}",
                    wrapped.1
                );

                assert_eq!(one.card, two.card, "{at}");
                assert_eq!(one.card.size.height, appearance::ui_size(132.), "{at}");
                assert_eq!(one.light, two.light, "{at}");
                assert_eq!((one.rows.len(), two.rows.len()), (4, 3), "{at}");
                whole(&two);
                assert_eq!(vertical(&one), vertical(&nord_layout(cx)), "{at}");
            }
        }

        let code = cx.read(|cx| app.read(cx).settings.code_text_size);
        cx.simulate_resize(size(px(1400.), px(2400.)));
        for interface in [11, 18] {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.settings.interface_text_size = interface;
                    appearance::apply_text_sizes(interface, code, window, cx);
                    app.notify_settings_page(cx);
                    cx.notify();
                })
            });
            settle(cx);
            let at = format!("at {interface} pt");
            show(cx, "tokyo-night", "Tokyo Night", false);
            let one = omarchy_layout(cx);
            assert_eq!(vertical(&one), vertical(&nord_layout(cx)), "{at}");
            show(cx, long, long_title, false);
            let two = omarchy_layout(cx);
            assert_eq!(one.card, two.card, "{at}");
            assert!(one.caption.size.height < two.caption.size.height, "{at}");
            assert!(!two.rows.is_empty(), "{at}: {two:?}");
            whole(&two);
            show(cx, "tokyo-night", "Tokyo Night", false);
            let again = omarchy_layout(cx);
            assert_eq!(vertical(&again), vertical(&one), "{at}");
        }
    }

    #[gpui::test]
    fn an_omarchy_selection_without_its_reader_is_the_default_theme(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.theme = ThemeSelection::Omarchy;
                app.settings.follow_system = false;
                app.apply_appearance(window, cx);
            })
        });
        settle(cx);
        let midnight = ThemeSelection::BuiltIn(ThemeChoice::Midnight);
        let resolved = |cx: &mut VisualTestContext| {
            cx.read(|cx| {
                let app = app.read(cx);
                let default = AppSettings {
                    theme: ThemeSelection::default(),
                    ..app.settings.clone()
                };
                (
                    app.effective_theme(cx),
                    default.resolved_theme(
                        matches!(
                            cx.window_appearance(),
                            WindowAppearance::Light | WindowAppearance::VibrantLight
                        ),
                        &[],
                    ),
                    app.selected_theme_card(cx),
                    app.follows_desktop_theme(cx),
                )
            })
        };
        let (effective, default, selected, locked) = resolved(cx);
        assert_eq!(
            (effective, selected, locked),
            (default, Some(midnight), false)
        );
        let check = miniature(cx, &app, midnight);
        assert!(drawn(cx, format!("theme-check-{check}")).is_some());
        assert!(!page_shows(cx, "settings-theme-group-desktop"));
        page_shows(cx, "follow-system-switch");
        let unlocked = "Braden in Light Mode; your selected dark palette in Dark Mode.";
        let row = cx.read(|cx| app.read(cx).follow_system_row.borrow().clone().unwrap());
        assert_eq!(
            (row.0, row.1, row.2.to_string()),
            (false, false, unlocked.into())
        );

        let switch = shown(cx, "follow-system-switch").expect("the Follow system switch");
        cx.simulate_click(switch.center(), Modifiers::default());
        settle(cx);
        let (effective, default, selected, locked) = resolved(cx);
        assert_eq!((effective, selected, locked), (default, None, false));
        assert!(cx.read(|cx| app.read(cx).settings.follow_system));
        assert_eq!(
            cx.read(|cx| app.read(cx).settings.theme),
            ThemeSelection::Omarchy
        );
    }
}
