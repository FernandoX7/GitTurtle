use crate::*;
use appearance::Density;
#[cfg(test)]
use appearance::ThemeChoice;
use appearance::custom::{CustomTheme, ThemeSelection};
use columns::{ColumnId, ColumnSettings};
use gitturtle_core::WriteCommand;
use gitturtle_settings_ui::theme_editor::ThemeEditorHost;
use preferences::DisplayChoice;
use std::rc::Rc;

#[cfg(test)]
pub(crate) use gitturtle_settings_ui::settings::SettingsPage;
pub(crate) use gitturtle_settings_ui::settings::{
    PageKey, SettingsHost, SettingsRenderSnapshot, SettingsUi, ThemeCardStore, UpdatesSnapshot,
};
#[cfg(all(test, target_os = "linux"))]
pub(crate) use gitturtle_settings_ui::settings_widgets::OMARCHY_CHOICE_WAIT;
#[cfg(target_os = "linux")]
pub(crate) use gitturtle_settings_ui::settings_widgets::OmarchyChoice;
#[cfg(test)]
pub(crate) use gitturtle_settings_ui::settings_widgets::{
    CardPart, FOLLOW_SYSTEM, page_shows, shown, switch_built, switch_row,
};
pub(crate) use gitturtle_settings_ui::settings_widgets::{
    CardSlots, DisplaySetting, ListScales, PageStep, ThemeCardBody, ThemePreviewBody,
    rescale_list_scroll,
};

/// Baselines distinguish a saved value moving externally from an unfinished edit.
pub(super) type DraftState = gitturtle_settings_ui::settings_widgets::DraftState<
    crate::commit_drafts::CoalescingSaver<(), AppSettings>,
>;

struct AppSettingsHost(WeakEntity<GitTurtle>);

impl SettingsHost for AppSettingsHost {
    fn prepare_render(&self, window: &Window, cx: &mut App) -> Option<SettingsRenderSnapshot> {
        use gitturtle_updater::{InstallOrigin, UpdaterState as EngineState};

        self.0
            .update(cx, |app, cx| {
                app.picker_cards.0.borrow_mut().clear();
                app.ensure_theme_cards(cx);
                app.sync_theme_cards(cx);
                let ui = app.settings_ui.as_ref()?;
                let snap = crate::updater::AppUpdater::snapshot(cx);
                let now_unix = crate::updater::current_unix_secs();
                let can_cancel = if snap.uses_sparkle {
                    snap.draining_for_restart
                        || matches!(snap.state, EngineState::WaitingForGitWrites { .. })
                } else {
                    snap.state.is_busy() || snap.draining_for_restart
                } && !matches!(snap.state, EngineState::Installing { .. });
                let can_review = matches!(
                    snap.state,
                    EngineState::Available(_)
                        | EngineState::ReadyToInstall { .. }
                        | EngineState::ManagedByPackageManager { .. }
                ) || (!snap.uses_sparkle
                    && matches!(snap.state, EngineState::Error { .. }));
                let repository = app.repository.as_ref().map(|repository| {
                    let path = repository.path();
                    (path.to_owned(), app.project_name(path))
                });
                Some(SettingsRenderSnapshot {
                    settings: app.settings.clone(),
                    custom_themes: app.custom_themes.clone(),
                    picker_cards: app.picker_cards.clone(),
                    theme_previews: app.theme_previews.clone(),
                    theme_card_bodies: app.theme_card_bodies.clone(),
                    theme_card_focus: app.theme_card_focus.clone(),
                    focus_ring: app.focus_ring.clone(),
                    theme_editor: app.theme_editor.clone(),
                    operation_error: app.operation_error.as_ref().map(ToString::to_string),
                    busy: app.operation_busy.is_some(),
                    looks_busy: app.operation_shown().is_some(),
                    status: app.status.clone(),
                    profile: app.profile.clone(),
                    loaded_identity: app.loaded_identity().cloned(),
                    identity_wait: app.identity_wait(),
                    repository,
                    marked: app.shown_tab_unavailable(),
                    project_pane_held_back: app.settings.project_pane
                        && !app.project_pane_fits(window),
                    project_pane_held_back_description: crate::project_pane::HELD_BACK_DESCRIPTION,
                    unavailable_reason: crate::branch_actions::UNAVAILABLE_REASON,
                    unavailable_way_back: crate::branch_actions::UNAVAILABLE_WAY_BACK,
                    macos_terminals: if cfg!(target_os = "macos") {
                        crate::platform_polish::detected_macos_terminals()
                    } else {
                        &[]
                    },
                    updates: UpdatesSnapshot {
                        version: build_info::VERSION,
                        build_number: build_info::BUILD_NUMBER,
                        install_label: snap.origin.label().into(),
                        can_self_update: snap.origin.can_self_update(),
                        can_check_manually: snap.can_check_manually,
                        uses_sparkle: snap.uses_sparkle,
                        draining_for_restart: snap.draining_for_restart,
                        is_busy: snap.state.is_busy(),
                        is_dev_build: matches!(snap.origin, InstallOrigin::MacosDevBuild),
                        is_custom_or_dev: matches!(snap.origin, InstallOrigin::CustomOrDev { .. }),
                        is_system_read_only: matches!(
                            snap.origin,
                            InstallOrigin::SystemReadOnly { .. }
                        ),
                        can_review,
                        can_cancel,
                        auto_check_updates: snap.auto_check_updates,
                        auto_install_on_quit: snap.auto_install_on_quit,
                        last_checked: crate::updater::format_last_checked(
                            snap.last_checked_unix,
                            now_unix,
                        ),
                        status_summary: crate::updater::sanitize_ui_text(&snap.status_summary),
                        managed_command: snap.origin.update_command(),
                        ready_on_quit: snap
                            .ready_on_quit
                            .as_ref()
                            .map(|(v, b)| (crate::updater::sanitize_ui_text(v), *b)),
                        store_corrupt: snap
                            .store_corrupt
                            .as_deref()
                            .map(crate::updater::sanitize_ui_text),
                        store_path: snap
                            .store_path
                            .as_ref()
                            .map(|p| crate::updater::sanitize_ui_text(&p.display().to_string())),
                        reset_error: snap
                            .reset_error
                            .as_deref()
                            .map(crate::updater::sanitize_ui_text),
                        reset_in_flight: snap.reset_in_flight,
                        revision_count: snap.revision_count,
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
        Rc::new(crate::theme_editor::AppThemeEditorHost(self.0.clone()))
    }

    fn set_density(&self, density: Density, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            if this.settings.density != density {
                this.settings.density = density;
                this.save_preferences(window, cx);
            }
        });
    }

    fn set_follow_system(&self, checked: bool, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            if this.follows_desktop_theme(cx) {
                return;
            }
            this.settings.follow_system = checked;
            this.apply_appearance(window, cx);
            this.save_preferences(window, cx);
        });
    }

    fn set_system_accent(&self, checked: bool, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.settings.system_accent = checked;
            crate::appearance::sync_macos_system_accent(cx);
            this.apply_appearance(window, cx);
            this.save_preferences(window, cx);
        });
    }

    fn set_system_code_font(&self, checked: bool, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            if this.settings.system_code_font != checked {
                this.settings.system_code_font = checked;
                #[cfg(target_os = "linux")]
                crate::desktop_text::set_system_code_font(checked, cx);
                this.save_preferences(window, cx);
            }
        });
    }

    fn choose_text_size(&self, code: bool, size: u8, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.choose_text_size(code, size, window, cx);
        });
    }

    fn choose_display(
        &self,
        setting: DisplaySetting,
        choice: DisplayChoice,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _ = self.0.update(cx, |this, cx| {
            this.choose_display(setting, choice, window, cx);
        });
    }

    fn choose_theme(&self, theme: ThemeSelection, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.choose_theme(theme, window, cx);
        });
    }

    fn set_code_font(&self, font: String, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.set_code_font_pref(font, window, cx);
        });
    }

    fn set_tab_width(&self, width: u8, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.set_tab_width_pref(width, window, cx);
        });
    }

    fn set_diff_word_wrap(&self, wrap: bool, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.set_diff_word_wrap(wrap, window, cx);
        });
    }

    fn set_diff_algorithm(
        &self,
        alg: preferences::DiffAlgorithmPref,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _ = self.0.update(cx, |this, cx| {
            this.set_diff_algorithm_pref(alg, window, cx);
        });
    }

    fn set_graph_spacing(&self, spacing: u8, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.settings.graph_spacing = spacing;
            this.save_preferences(window, cx);
        });
    }

    fn set_column_visible(&self, id: ColumnId, visible: bool, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            if this.settings.columns.get(id).visible != visible {
                this.settings.columns.set_visible(id, visible);
                this.save_preferences(window, cx);
            }
        });
    }

    fn reset_columns(&self, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            if this.settings.columns != ColumnSettings::default() {
                this.settings.columns.reset();
                this.history_horizontal.set_offset(point(px(0.), px(0.)));
                this.save_preferences(window, cx);
            }
        });
    }

    fn save_external_editor(&self, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            if let Some(ui) = &this.settings_ui {
                this.settings.external_editor = ui.editor.read(cx).value().trim().to_owned();
                this.save_preferences(window, cx);
            }
        });
    }

    fn save_external_terminal(&self, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            if let Some(ui) = &this.settings_ui {
                this.settings.external_terminal = ui.terminal.read(cx).value().trim().to_owned();
                this.save_preferences(window, cx);
            }
        });
    }

    fn select_external_terminal_preset(
        &self,
        value: &'static str,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _ = self.0.update(cx, |this, cx| {
            this.settings.external_terminal = value.to_owned();
            if let Some(ui) = &this.settings_ui {
                ui.terminal.update(cx, |input, cx| {
                    input.set_value(value, window, cx);
                });
            }
            this.save_preferences(window, cx);
        });
    }

    fn set_reopen_last(&self, checked: bool, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            if this.settings.reopen_last != checked {
                this.settings.reopen_last = checked;
                this.save_preferences(window, cx);
            }
        });
    }

    fn switch_project_pane(&self, checked: bool, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.switch_project_pane(checked, window, cx);
        });
    }

    fn save_default_branch(&self, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.save_default_branch(window, cx);
        });
    }

    fn save_identity(&self, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.save_identity(window, cx);
        });
    }

    fn reset_identity_edits(&self, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.reset_identity_edits(window, cx);
        });
    }

    fn open_profiles(&self, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.open_profiles(window, cx);
        });
    }

    fn show_projects(&self, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.show_projects(window, cx);
        });
    }

    fn remove_custom_command(&self, id: &str, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.remove_custom_command(id, window, cx);
        });
    }

    fn save_custom_command(
        &self,
        command: preferences::CustomCommand,
        window: &mut Window,
        cx: &mut App,
    ) -> anyhow::Result<()> {
        self.0
            .update(cx, |this, cx| this.save_custom_command(command, window, cx))
            .unwrap_or_else(|_| Err(anyhow::anyhow!("window closed")))
    }

    fn tab_theme_rows(&self, forward: bool, window: &mut Window, cx: &mut App) -> bool {
        self.0
            .update(cx, |this, cx| this.tab_theme_rows(forward, window, cx))
            .unwrap_or(false)
    }

    fn field_enter(&self, event: &KeyDownEvent, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.settings_field_enter(event, window, cx);
        });
    }

    fn save_preferences(&self, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.save_preferences(window, cx);
        });
    }

    fn check_for_updates(&self, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.check_for_updates(window, cx);
        });
    }

    fn review_update(&self, uses_sparkle: bool, window: &mut Window, cx: &mut App) {
        if uses_sparkle {
            crate::updater::AppUpdater::check_for_updates_manual(cx);
        } else {
            let _ = self.0.update(cx, |this, cx| {
                this.open_update_review_dialog(window, cx);
            });
        }
    }

    fn cancel_update(&self, cx: &mut App) {
        crate::updater::AppUpdater::cancel_active_operation(cx);
    }

    fn reset_corrupt_updater_store(&self, cx: &mut App) {
        crate::updater::AppUpdater::reset_corrupt_store(cx);
    }

    fn set_auto_check_updates(&self, checked: bool, cx: &mut App) {
        crate::updater::AppUpdater::set_auto_check(checked, cx);
    }

    fn set_auto_install_on_quit(&self, checked: bool, cx: &mut App) {
        crate::updater::AppUpdater::set_auto_install_on_quit(checked, cx);
    }

    #[cfg(test)]
    fn record_card_names(&self, names: Vec<(String, String)>, cx: &App) {
        let _ = self
            .0
            .read_with(cx, |app, _| *app.card_names.borrow_mut() = names);
    }

    #[cfg(test)]
    fn record_follow_system_row(&self, row: (bool, bool, SharedString), cx: &App) {
        let _ = self
            .0
            .read_with(cx, |app, _| app.follow_system_row.replace(Some(row)));
    }
}

impl GitTurtle {
    pub(super) fn subscribe_settings_inputs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(any(target_os = "linux", test))]
        {
            let mut applied_scale = appearance::desktop_text_scale();
            self.subscriptions
                .push(cx.observe_global_in::<appearance::DesktopTextScale>(
                    window,
                    move |this, window, cx| {
                        let scale = cx.global::<appearance::DesktopTextScale>().0;
                        if scale != applied_scale {
                            let ratio = scale / applied_scale;
                            let interface = f32::from(this.settings.interface_text_size)
                                / f32::from(appearance::DEFAULT_INTERFACE_TEXT_SIZE);
                            let lists = ListScales::new(
                                interface * applied_scale,
                                interface * scale,
                                this.settings.density,
                                window,
                            );
                            applied_scale = scale;
                            this.rescale_text_viewports(lists, ratio, cx);
                        }
                    },
                ));
        }
        // Status replies can change the effective identity while Settings is
        // visible. Reconcile after parent notifications, outside rendering,
        // and ask the cached page for a frame when state it shows from the
        // rest of the app has moved (`reconcile_settings_page`).
        self.subscriptions
            .push(cx.observe_in(&cx.entity(), window, |this, _, window, cx| {
                if this.page == AppPage::Settings {
                    this.ensure_settings_ui(window, cx);
                    this.ensure_theme_cards(cx);
                }
                this.sync_settings_drafts(window, cx);
                this.reconcile_settings_page(cx);
                if this.page == AppPage::Settings {
                    this.sync_theme_cards(cx);
                }
                // Every page change notifies the app: the desktop's Omarchy
                // theme is watched while Settings can show its card.
                #[cfg(target_os = "linux")]
                appearance::omarchy::show(this.page == AppPage::Settings, cx);
            }));
        // A change in one of the page's inputs reaches the page through its
        // own observation of the input (`SettingsPage::new`); the app has
        // nothing outside the page that shows an unsaved value. Return in a
        // field saves from the page's key-down listener
        // (`Self::settings_field_enter`).
    }

    /// Lazily constructs the Settings page view and its four text inputs on
    /// first entry to Settings.
    pub(super) fn ensure_settings_ui(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> &SettingsUi {
        if self.settings_ui.is_none() {
            let host: Rc<dyn SettingsHost> = Rc::new(AppSettingsHost(cx.entity().downgrade()));
            self.settings_ui = Some(SettingsUi::new(host, &self.settings, window, cx));
        }
        self.settings_ui
            .as_ref()
            .expect("settings_ui was just initialized")
    }

    /// Lazily constructs the retained theme picker miniatures, card bodies, and
    /// card focus handles on first entry to Settings.
    pub(super) fn ensure_theme_cards(&mut self, cx: &mut Context<Self>) {
        gitturtle_settings_ui::settings::ensure_theme_cards(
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

    #[cfg(test)]
    pub(crate) fn settings_page_for_test(&self) -> Entity<SettingsPage> {
        self.settings_ui
            .as_ref()
            .expect("settings UI initialized before accessing settings_page")
            .page
            .clone()
    }

    #[cfg(test)]
    pub(crate) fn identity_name_for_test(&self) -> Entity<InputState> {
        self.settings_ui
            .as_ref()
            .expect("settings UI initialized before accessing identity_name")
            .identity_name
            .clone()
    }

    #[cfg(test)]
    pub(crate) fn identity_email_for_test(&self) -> Entity<InputState> {
        self.settings_ui
            .as_ref()
            .expect("settings UI initialized before accessing identity_email")
            .identity_email
            .clone()
    }

    #[cfg(test)]
    pub(crate) fn settings_branch_for_test(&self) -> Entity<InputState> {
        self.settings_ui
            .as_ref()
            .expect("settings UI initialized before accessing settings_branch")
            .branch
            .clone()
    }

    #[cfg(test)]
    pub(crate) fn settings_editor_for_test(&self) -> Entity<InputState> {
        self.settings_ui
            .as_ref()
            .expect("settings UI initialized before accessing settings_editor")
            .editor
            .clone()
    }

    /// Return in the Default branch field saves it, and in Name or Email the
    /// repository's Git identity, once per press: a plain Enter (Shift-Enter
    /// too) going down, not marked held, not repeating the press the toolkit
    /// recorded (`enter_press_is_repeat`), in the field focused as that press
    /// began (`enter_press_began_on`), the conditions a dialog's default
    /// action keeps and the project hub's fields keep. The page's key-down
    /// listener asks, after the field's own Enter has let the key go on. The
    /// fields saved on their own `PressEnter`, which the field sends for
    /// every Enter key-down, a held key's repeats included on every platform,
    /// so a held Return after an identity write that failed at once began
    /// another Git configuration write on each repeat. The secondary Enter
    /// (Command-Enter on macOS, Control-Enter elsewhere) saves nothing: on
    /// macOS it records no press, since Cocoa sends no key-up for a key
    /// pressed with Command held, so its repeats could not be told from
    /// presses. Neither does an Alt- or Fn-Enter.
    fn settings_field_enter(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let modifiers = &event.keystroke.modifiers;
        if event.keystroke.key != "enter"
            || event.is_held
            || modifiers.control
            || modifiers.alt
            || modifiers.platform
            || modifiers.function
        {
            return;
        }
        let Some(ui) = &self.settings_ui else {
            return;
        };
        let Some((index, field)) = [&ui.branch, &ui.identity_name, &ui.identity_email]
            .into_iter()
            .map(|field| field.read(cx).focus_handle(cx))
            .enumerate()
            .find(|(_, field)| field.is_focused(window))
        else {
            return;
        };
        if gpui_kit::base::enter_press_is_repeat(window, cx)
            || !gpui_kit::base::enter_press_began_on(&field, window, cx)
        {
            return;
        }
        if index == 0 {
            self.save_default_branch(window, cx);
        } else {
            self.save_identity(window, cx);
        }
    }

    /// The page for `GitTurtle::render`: the [`SettingsPage`] view, cached so
    /// a frame that alters nothing on it replays its layout and paint. GPUI
    /// collects accessibility nodes only while an element is prepainted, so
    /// while assistive technology is reading the window the page is embedded
    /// uncached and built every frame.
    pub(super) fn settings_page_element(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ensure_theme_cards(cx);
        let picker_cards = self.picker_cards.clone();
        let ui = self.ensure_settings_ui(window, cx);
        gitturtle_settings_ui::settings::settings_page_element(ui, &picker_cards, window)
    }

    /// Have the next frame build the Settings page again. Every site that
    /// alters what the page shows calls this beside its own `cx.notify()`;
    /// the page is a cached view, so a notification of the app alone would
    /// draw the window with the page replayed from the previous frame. The
    /// sites are enumerated in `crates/app/docs/content-and-layout.md`.
    ///
    /// This notifies the page's entity without leasing it, so it is safe from
    /// any app method, including ones the page's own render calls.
    pub(super) fn notify_settings_page(&self, cx: &mut App) {
        gitturtle_settings_ui::settings::notify_settings_page(self.settings_ui.as_ref(), cx);
    }

    /// Page Up and Page Down move the Settings page by most of its viewport,
    /// as they move the commit message; Home and End go to its top and
    /// bottom. On another page the key goes on to the focused view.
    pub(super) fn scroll_settings_page(&self, step: PageStep, cx: &mut Context<Self>) {
        if self.page != AppPage::Settings {
            cx.propagate();
            return;
        }
        gitturtle_settings_ui::settings::scroll_settings_page(
            self.settings_ui.as_ref(),
            &self.theme_editor,
            step,
            cx,
        );
    }

    /// What the page shows that other features change: the operation error
    /// and busy state (`workspace::write` and its completion), the status
    /// line, the effective identity a status reply resolves and the open
    /// repository a tab switch replaces. Those sites notify the app, not the
    /// page; the app's self-observer compares this key with the one the page
    /// last built from and notifies the page on a difference.
    fn settings_page_key(&self, cx: &App) -> PageKey {
        PageKey {
            error: self.operation_error.as_ref().map(ToString::to_string),
            busy: self.operation_busy.is_some(),
            looks_busy: self.operation_shown().is_some(),
            status: self.status.clone(),
            profile: self.profile.clone(),
            identity_loaded: self.loaded_identity().is_some(),
            identity_wait: self.identity_wait(),
            repository: self.repository.as_ref().map(|repository| {
                let path = repository.path();
                (path.to_owned(), self.project_name(path))
            }),
            marked: self.shown_tab_unavailable(),
            code_font: self.settings.code_font.clone(),
            diff_word_wrap: self.settings.diff_word_wrap,
            tab_width: self.settings.tab_width,
            diff_algorithm: self.settings.diff_algorithm,
            custom_commands: self.settings.custom_commands.clone(),
            updater_revision: crate::updater::AppUpdater::snapshot(cx).revision_count,
        }
    }

    fn reconcile_settings_page(&self, cx: &mut Context<Self>) {
        if self.page != AppPage::Settings {
            return;
        }
        let Some(ui) = &self.settings_ui else {
            return;
        };
        let key = self.settings_page_key(cx);
        if ui
            .page
            .read(cx)
            .seen
            .as_ref()
            .is_some_and(|seen| *seen != key)
        {
            self.notify_settings_page(cx);
        }
    }

    pub(super) fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::updater::AppUpdater::refresh_sparkle_settings(cx);
        self.ensure_settings_ui(window, cx);
        self.ensure_theme_cards(cx);
        if self.page != AppPage::Settings {
            self.page_origin = self.page;
            self.theme_editor.settings_entered();
        }
        self.capture_page_return_focus(window, cx);
        self.page = AppPage::Settings;
        // Cancels every review being prepared, and runs the read Changes
        // asked for meanwhile, which their ends would have run: clicking the
        // tab back, which reads nothing, once left Refresh unrun.
        self.end_preparations(page_navigation::PageSwitch::Away, window, cx);
        self.column_menu = false;
        self.column_drag = None;
        self.image_drag = None;
        self.end_image_drag();
        self.sync_settings_drafts(window, cx);
        // Focus opens on the page's first control, inside the page so the
        // application's keys still reach the window's handlers, with its
        // ring drawn and the page scrolled to show it, as a key moving focus
        // there would, whether a key or a click opened the page.
        let first = self.settings_first_control(cx);
        window.focus(&first, cx);
        self.focus_ring.mark(window);
        self.theme_editor.page().reveal_next_focus();
        self.repaint_page(window, cx);
    }

    /// The control Settings opens with focus on, its first: Follow system
    /// appearance, or, while the desktop's Omarchy theme decides the
    /// appearance and that switch is unavailable, the selected theme's card.
    /// The page opened with focus on the window's root, which draws nothing,
    /// so nothing showed where the keyboard stood until a Tab landed on the
    /// tab strip.
    fn settings_first_control(&self, cx: &mut App) -> FocusHandle {
        gitturtle_settings_ui::settings::settings_first_control(
            &self.settings,
            &self.theme_card_focus,
            &self.theme_editor,
            &self.app_focus,
            cx,
        )
    }

    pub(super) fn capture_page_return_focus(&mut self, window: &Window, cx: &App) {
        if self.page == AppPage::Repository {
            pdf_view::pause(self.content.as_deref());
            model_view::pause(self.content.as_deref());
            markdown_view::pause(self.content.as_deref());
            self.page_return_focus = native_accessibility::pointer_menu_return(window, cx)
                .unwrap_or_else(|| window.focused(cx));
        }
    }

    /// The Git identity Settings has loaded, the one answer its fields'
    /// fill, Save repository identity, Reset edits, their handlers, the
    /// identity line, the signing line and the note all ask: the identity
    /// read for the repository the tab now shows, and since its mark where
    /// it was marked ([`Self::read_since_the_mark`]). The window's identity
    /// goes as another repository is shown (`forget_repository_state`, a
    /// warm tab's own restored), so one held is the shown repository's. Until
    /// such a read lands Settings has none (decided 2026-11-15: a write acts
    /// only on the captured repository and on values read from it, and
    /// nothing from before the mark): on a cold tab until its status read
    /// lands, for good where that read fails, on a marked tab, after a
    /// Refresh's snapshot has cleared the mark in place, and in a tab left
    /// meanwhile and come back to. Each asked the window's identity alone,
    /// or nothing: Save, offered whenever none was held, wrote the Name and
    /// Email another repository's read had left in the fields into the one
    /// shown, and after a mark the ones read before it.
    pub(super) fn loaded_identity(&self) -> Option<&gitturtle_core::GitProfile> {
        (self.profile.as_ref()).filter(|_| self.repository.is_some() && self.read_since_the_mark())
    }

    /// Why Save repository identity and Reset edits are refused where no
    /// identity is loaded ([`Self::loaded_identity`]), in the words the
    /// bar's Fetch, Pull and Push give for the same two states of the same
    /// read: "Reading the working tree…" while the working state, which
    /// brings the identity, is read or waits to be
    /// (`working_read_pending`), "Working tree not read · Refresh" where
    /// none is, as after a read that failed. `None` where one is loaded,
    /// with no repository shown, and on a marked tab, whose own words win.
    fn identity_wait(&self) -> Option<&'static str> {
        if self.repository.is_none()
            || self.shown_tab_unavailable()
            || self.loaded_identity().is_some()
        {
            return None;
        }
        Some(if self.working_read_pending() {
            crate::workspace::READING_WORKING_TREE
        } else {
            crate::workspace::NOT_READ_REASON
        })
    }

    /// Reset edits: Name and Email take the loaded identity again, which
    /// becomes what they were last filled with. Refused while a write runs
    /// and where no identity is loaded ([`Self::loaded_identity`]), as its
    /// Button is, so a press that reaches it there restores nothing: it
    /// put the identity read before the mark back into both fields, to be
    /// kept as an edit and saved.
    pub(super) fn reset_identity_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.operation_busy.is_some() {
            return;
        }
        let Some(path) = self
            .repository
            .as_ref()
            .map(|repository| repository.path().to_owned())
        else {
            return;
        };
        let Some(read) = self
            .loaded_identity()
            .map(|profile| (profile.name.clone(), profile.email.clone()))
        else {
            return;
        };
        let Some(ui) = &self.settings_ui else {
            return;
        };
        let inputs = [ui.identity_name.clone(), ui.identity_email.clone()];
        for (input, value) in inputs.iter().zip([&read.0, &read.1]) {
            input.update(cx, |input, cx| input.set_value(value.clone(), window, cx));
        }
        self.settings_drafts.reset_identity(Some(&path), read);
    }

    fn sync_settings_drafts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // On every page: a mark comes and goes behind any of them, and what
        // a read left in the fields goes with it.
        self.note_the_mark();
        self.withhold_identity_fields(window, cx);
        if self.page != AppPage::Settings {
            return;
        }
        let branch = self.ensure_settings_ui(window, cx).branch.clone();
        if let Some(value) = self.settings_drafts.branch_update(
            &self.settings.default_branch,
            branch.read(cx).value().as_ref(),
        ) {
            branch.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        self.sync_identity_fields(window, cx);
    }

    /// With no identity loaded for the repository Name and Email hold text
    /// for ([`Self::loaded_identity`]), empties each holding a value read
    /// from it (`DraftState::was_read`), to wait with its placeholder for
    /// the read that loads one, while text the person typed and has not
    /// saved is theirs and stays as typed (decided 2026-11-14). On every
    /// page, as the app notifies: a field's text is the person's only if
    /// they typed it, whichever page shows as the mark or the read lands.
    /// Done only while Settings showed, a Name typed there and left unsaved
    /// kept the Email read before a mark that came and went behind History,
    /// both taken for one unfinished edit as the read after the mark landed,
    /// and Save wrote that Email over the one configured since (the code
    /// re-check of FU44-D11).
    fn withhold_identity_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ui) = &self.settings_ui else {
            return;
        };
        let fields = [ui.identity_name.clone(), ui.identity_email.clone()];
        let Some(path) = self
            .workspace
            .repository
            .as_ref()
            .map(|repository| repository.path())
        else {
            return;
        };
        if self.loaded_identity().is_some() {
            return;
        }
        let Some(baseline) = (self.settings_drafts.identity.as_mut())
            .filter(|(scope, _)| scope.as_path() == path)
            .and_then(|(_, filled)| filled.take())
        else {
            return;
        };
        // What the window holds, where it holds one, is not loaded: read
        // before the mark, as the baseline was.
        let read = self
            .profile
            .as_ref()
            .map(|profile| (profile.name.clone(), profile.email.clone()));
        for (index, field) in fields.iter().enumerate() {
            let value = field.read(cx).value();
            if !value.is_empty() && DraftState::was_read(&baseline, read.as_ref(), index, &value) {
                field.update(cx, |input, cx| input.set_value("", window, cx));
            }
        }
    }

    /// Brings Name and Email to the repository shown and the identity loaded
    /// for it ([`Self::loaded_identity`]), as Settings is shown, as the app
    /// notifies while it is, and before Save reads them:
    ///
    /// - Holding text for another repository, read or typed, both take the
    ///   loaded identity, or wait empty: nothing of another repository
    ///   follows to this one. Left as they were while none was loaded, they
    ///   kept the other's Name and Email for Save to write here, and as the
    ///   tab was marked they were taken for the person's typing and kept
    ///   through the mark (the security re-check of FU44-D10, X1 and X2).
    /// - With none loaded, each holding a value read from the repository
    ///   waits empty ([`Self::withhold_identity_fields`]).
    /// - As one is loaded after such a wait, each still empty takes what it
    ///   found, which is what the fields were last filled with, so typing
    ///   meanwhile stays an edit.
    /// - Loaded before and now, they follow the read unless they hold an
    ///   unfinished edit (`DraftState::identity_update`).
    fn sync_identity_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.withhold_identity_fields(window, cx);
        let Some(ui) = &self.settings_ui else {
            return;
        };
        let fields = [ui.identity_name.clone(), ui.identity_email.clone()];
        let Some(path) = self
            .workspace
            .repository
            .as_ref()
            .map(|repository| repository.path())
        else {
            return;
        };
        let loaded = self
            .loaded_identity()
            .map(|profile| (profile.name.clone(), profile.email.clone()));
        // A field given the value it holds would only draw the window again.
        let set = |index: usize, value: &str, window: &mut Window, cx: &mut Context<Self>| {
            if fields[index].read(cx).value().as_ref() != value {
                fields[index].update(cx, |input, cx| {
                    input.set_value(value.to_owned(), window, cx)
                });
            }
        };
        let filled = match &mut self.settings_drafts.identity {
            Some((scope, filled)) if scope.as_path() == path => filled,
            held => {
                let (name, email) = loaded.clone().unwrap_or_default();
                set(0, &name, window, cx);
                set(1, &email, window, cx);
                *held = Some((path.to_owned(), loaded));
                return;
            }
        };
        match (filled.as_mut(), loaded) {
            // Emptied already of what a read left, and waiting.
            (_, None) => {}
            (None, Some(read)) => {
                for (index, value) in [&read.0, &read.1].into_iter().enumerate() {
                    if fields[index].read(cx).value().is_empty() {
                        set(index, value, window, cx);
                    }
                }
                *filled = Some(read);
            }
            (Some(_), Some(read)) => {
                let edited = (
                    fields[0].read(cx).value().to_string(),
                    fields[1].read(cx).value().to_string(),
                );
                if let Some((name, email)) =
                    self.settings_drafts.identity_update(path, &read, &edited)
                {
                    set(0, &name, window, cx);
                    set(1, &email, window, cx);
                }
            }
        }
    }

    /// Whether Settings' Name or Email holds keyboard focus.
    pub(super) fn identity_field_focused(&self, window: &Window, cx: &App) -> bool {
        let Some(ui) = &self.settings_ui else {
            return false;
        };
        [&ui.identity_name, &ui.identity_email]
            .into_iter()
            .any(|field| field.focus_handle(cx).is_focused(window))
    }

    /// This method never replaces current UI settings with an older disk reply.
    /// The dedicated executor serializes these saves with recent-project writes,
    /// coalescing rapid toggles onto the latest settings state.
    pub(super) fn save_preferences(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.normalize();
        if let Err(error) = self.settings.validate() {
            self.operation_error = Some(format!("Could not save settings: {error:#}").into());
            self.settings_drafts.failed_save = Some(self.settings.clone());
            cx.notify();
            return;
        }
        let submitted = self.settings.clone();
        let response = self.settings_drafts.saver.queue_with(
            &self.preferences_writer,
            (),
            submitted,
            |pending| {
                let Some(settings) = pending.get(&()) else {
                    return Ok(());
                };
                Preferences::save_settings(settings).map(|_| ())
            },
        );
        if let Some(response) = response {
            self.settings_drafts.save_generation =
                self.settings_drafts.save_generation.wrapping_add(1);
            let generation = self.settings_drafts.save_generation;
            cx.spawn_in(window, async move |this, cx| {
                let result = response.await.unwrap_or_else(|_| {
                    Err(anyhow::anyhow!(
                        "The settings writer stopped before reporting a result"
                    ))
                });
                let _ =
                    this.update_in(cx, |this, window, cx| {
                        if this.settings_drafts.save_generation != generation {
                            return;
                        }
                        if let Err(ref error) = result
                            && error.is::<operations::Busy>()
                        {
                            this.ask_again_to_save_preferences(window, cx);
                            return;
                        }
                        let error_before = this.operation_error.clone();
                        let status_before = this.status.clone();
                        match result {
                            Ok(_) => {
                                // Only suppress stale success notices when a newer
                                // save is still pending; failed saves stay pending in
                                // CoalescingSaver for retry and must still report error.
                                if this.settings_drafts.saver.is_pending() {
                                    return;
                                }
                                if this.operation_error.as_ref().is_some_and(|error| {
                                    error.starts_with("Could not save settings:")
                                }) {
                                    this.operation_error = None;
                                }
                                this.settings_drafts.failed_save = None;
                                this.status = "Settings saved".into();
                            }
                            Err(error) => {
                                this.operation_error =
                                    Some(format!("Could not save settings: {error:#}").into());
                                this.settings_drafts.failed_save = Some(this.settings.clone());
                            }
                        }
                        // A completed save costs a whole-window frame, so it only asks
                        // for one when it changed something the window shows. Every
                        // theme switch after the first leaves both of these alone.
                        if this.status != status_before || this.operation_error != error_before {
                            cx.notify();
                        }
                    });
            })
            .detach();
        }
        cx.notify();
        self.notify_settings_page(cx);
    }

    pub(super) fn flush_preferences_non_destructive(&mut self) {
        if let Some(mut response) =
            self.settings_drafts
                .saver
                .flush_pending_with(&self.preferences_writer, |pending| {
                    let Some(settings) = pending.get(&()) else {
                        return Ok(());
                    };
                    Preferences::save_settings(settings).map(|_| ())
                })
        {
            let refused_busy = matches!(
                response.try_recv(),
                Ok(Some(Err(ref err))) if err.is::<crate::operations::Busy>()
            );
            drop(response);
            if !refused_busy {
                self.settings_drafts.retry = None;
            }
        }
    }

    pub(super) fn has_pending_preferences_save(&self) -> bool {
        self.settings_drafts.retry.is_some() || self.settings_drafts.saver.is_pending()
    }

    fn ask_again_to_save_preferences(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_drafts.retry.is_some() {
            return;
        }
        let retry = self.retry_refused_save(window, cx, |this, window, cx| {
            this.settings_drafts.retry = None;
            if this.settings_drafts.saver.is_pending() {
                this.save_preferences(window, cx);
            }
        });
        self.settings_drafts.retry = Some(retry);
    }

    fn choose_text_size(
        &mut self,
        code: bool,
        size: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let old_code = self.settings.code_text_size;
        let old_interface = self.settings.interface_text_size;
        if code {
            self.settings.code_text_size = size;
        } else {
            self.settings.interface_text_size = size;
        }
        self.settings.normalize();
        if (old_code, old_interface)
            == (
                self.settings.code_text_size,
                self.settings.interface_text_size,
            )
        {
            return;
        }
        let scale =
            appearance::desktop_text_scale() / f32::from(appearance::DEFAULT_INTERFACE_TEXT_SIZE);
        self.rescale_text_viewports(
            ListScales::new(
                f32::from(old_interface) * scale,
                f32::from(self.settings.interface_text_size) * scale,
                self.settings.density,
                window,
            ),
            f32::from(self.settings.code_text_size) / f32::from(old_code),
            cx,
        );
        appearance::apply_text_sizes(
            self.settings.interface_text_size,
            self.settings.code_text_size,
            window,
            cx,
        );
        self.save_preferences(window, cx);
    }

    /// Resize retained geometry without replacing editors, saving preferences,
    /// or issuing repository work. Desktop changes apply this in every window.
    pub(super) fn rescale_text_viewports(
        &mut self,
        lists: Option<ListScales>,
        code_ratio: f32,
        cx: &mut Context<Self>,
    ) {
        if code_ratio != 1.0 {
            for editor in [
                &self.patch_editor,
                &self.before_editor,
                &self.after_editor,
                &self.formatted_editor,
            ]
            .into_iter()
            .flatten()
            {
                text::rescale_editor(editor, code_ratio, cx);
            }
            if let Some(view) = &self.split_view {
                view.update(cx, |view, cx| view.rescale_code(code_ratio, cx));
            }
            self.file_history.rescale_code(code_ratio, cx);
            self.revision_inspection.rescale_code(code_ratio, cx);
            if let Some(view) = &self.conflict_view {
                view.update(cx, |view, cx| view.rescale_code(code_ratio, cx));
            }
        }
        if let Some(scales) = lists {
            for (scroll, ratio) in [
                (&self.history_scroll, scales.history),
                (&self.file_scroll, scales.files),
                (&self.working_scroll, scales.files),
                (&self.nav_scroll, scales.navigation),
            ] {
                rescale_list_scroll(scroll, ratio);
            }
            self.blame.rescale_lists(scales);
            self.file_history.rescale_lists(scales);
            self.revision_inspection.rescale_lists(scales);
            // Treat the next layout as a new baseline: revealing the selected
            // row here would discard an intentionally scrolled viewport.
            self.history_list_layout = None;
            self.file_list_layout = None;
        }
        self.repository_tabs
            .rescale_text_viewports(lists, code_ratio, cx);
        cx.notify();
    }
    /// A Reduce motion or Increase contrast segment pressed: the choice is
    /// kept, resolved with the desktop's answer and shown at once (a change
    /// of More contrast applies the theme again, traced as
    /// `gitturtle.contrast_apply_frame_ms` from here to the next frame), and
    /// saved.
    fn choose_display(
        &mut self,
        setting: DisplaySetting,
        choice: DisplayChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let started = trace_enabled().then(std::time::Instant::now);
        let current = match setting {
            DisplaySetting::ReduceMotion => &mut self.settings.reduce_motion,
            DisplaySetting::IncreaseContrast => &mut self.settings.increase_contrast,
        };
        if *current == choice {
            return;
        }
        *current = choice;
        native_accessibility::set_display_choices(&self.settings, cx);
        native_accessibility::sync_preferences(cx);
        self.show_display_preferences(started, window, cx);
        self.notify_settings_page(cx);
        cx.notify();
        self.save_preferences(window, cx);
    }

    /// The retained miniature that draws `selection`'s own palette. The lookup
    /// is by the selection stored beside each body, so neither the order of
    /// [`ThemeChoice::ALL`], nor the enum's discriminants, nor a custom id can
    /// pair a card with another theme's miniature. Every built-in and every
    /// saved custom theme has one: [`Self::set_custom_themes`] keeps the custom
    /// entries in step with `custom_themes`.
    #[cfg(test)]
    pub(super) fn theme_preview_body(
        &self,
        selection: ThemeSelection,
    ) -> &Entity<ThemePreviewBody> {
        gitturtle_settings_ui::settings::theme_preview_body(&self.theme_previews, selection)
    }

    /// Replace the saved custom themes and keep their picker miniatures in
    /// step: a theme keeps its retained body, which takes the new palette and
    /// notifies only when it changed; a new theme gets a body; a deleted
    /// theme's body is dropped. The cards' focus handles follow the same way.
    /// This is the only writer of `custom_themes`, so a custom card is never
    /// drawn without its miniature.
    pub(super) fn set_custom_themes(&mut self, themes: Vec<CustomTheme>, cx: &mut Context<Self>) {
        let ui = self.settings_ui.take();
        gitturtle_settings_ui::settings::set_custom_themes(
            ThemeCardStore {
                ready: &mut self.theme_cards_ready,
                custom_themes: &mut self.custom_themes,
                previews: &mut self.theme_previews,
                bodies: &mut self.theme_card_bodies,
                focus: &mut self.theme_card_focus,
            },
            themes,
            ui.as_ref(),
            cx,
        );
        self.settings_ui = ui;
        self.notify_settings_page(cx);
    }

    /// Linux: keep the Omarchy card's miniature, body and focus handle in step
    /// with what [`appearance::omarchy`] read, creating them the first time
    /// there is anything to show. Called when that state changes and when the
    /// window opens; returns the card.
    #[cfg(target_os = "linux")]
    fn sync_omarchy_card(&mut self, cx: &mut Context<Self>) -> Option<appearance::omarchy::Card> {
        gitturtle_settings_ui::settings::sync_omarchy_card(
            ThemeCardStore {
                ready: &mut self.theme_cards_ready,
                custom_themes: &mut self.custom_themes,
                previews: &mut self.theme_previews,
                bodies: &mut self.theme_card_bodies,
                focus: &mut self.theme_card_focus,
            },
            cx,
        )
    }

    /// Linux: the desktop's Omarchy theme was read again and something it
    /// shows changed. A selected Omarchy theme whose palette moved is applied
    /// through the one application path (not while the theme editor previews
    /// a draft, whose close applies the saved selection); anything else only
    /// redraws the picker card. `gitturtle.omarchy_apply_frame_ms` measures an
    /// application from the read's arrival to the next frame callback, except
    /// the window's first take (deferred from `GitTurtle::new`): that applies
    /// what launch read before the window existed, before its first frame is
    /// requested, and is no switch.
    #[cfg(target_os = "linux")]
    pub(super) fn omarchy_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(revision) = appearance::omarchy::card(cx).map(|card| card.revision) else {
            return;
        };
        if self.omarchy_revision == Some(revision) {
            return;
        }
        let first = self.omarchy_revision.is_none();
        self.omarchy_revision = Some(revision);
        let Some(card) = self.sync_omarchy_card(cx) else {
            return;
        };
        // A choice of the card waiting for its read applies what it finds
        // (`choose_omarchy`), so nothing applies here meanwhile. The palette
        // is compared as it would be applied: with More contrast on, the
        // applied global is the adjusted one, so the raw palette always
        // differed and every revision applied it again.
        if self.settings.theme == ThemeSelection::Omarchy
            && self.omarchy_choice.waiting.is_none()
            && self.theme_editor.preview().is_none()
            && self.effective_theme(cx).palette.as_applied(cx) != palette(cx)
        {
            self.apply_appearance(window, cx);
            if let (true, false, Some(arrived)) = (trace_enabled(), first, card.arrived) {
                Self::trace_next_frame("omarchy_apply_frame_ms", arrived, window);
            }
        } else {
            self.notify_settings_page(cx);
            cx.notify();
        }
    }

    /// The focus handle of `selection`'s picker card, found by the selection
    /// stored beside it, as [`Self::theme_preview_body`] finds its miniature.
    #[cfg(test)]
    pub(super) fn theme_card_focus(&self, selection: ThemeSelection) -> &FocusHandle {
        gitturtle_settings_ui::settings::theme_card_focus(&self.theme_card_focus, selection)
    }

    /// Theme switches restyle retained editors in place: no worker job, no
    /// content re-preparation. `gitturtle.theme_apply_frame_ms` measures this
    /// handler through the next frame callback under `GITTURTLE_TRACE`, for a
    /// built-in and a custom selection alike; for the Omarchy card, through
    /// the frame after the application its read decides (`choose_omarchy`).
    pub(super) fn choose_theme(
        &mut self,
        theme: ThemeSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let started = trace_enabled().then(std::time::Instant::now);
        if self.settings.theme == theme && !self.settings.follow_system {
            return;
        }
        if let ThemeSelection::Custom(id) = theme
            && !self.custom_themes.iter().any(|saved| saved.id == id)
        {
            // A card exists only for a saved theme; a click that lands after
            // its delete must not select what the store no longer holds.
            return;
        }
        self.settings.theme = theme;
        self.settings.follow_system = false;
        #[cfg(target_os = "linux")]
        {
            self.omarchy_choice.waiting = None;
            if theme == ThemeSelection::Omarchy && self.choose_omarchy(started, window, cx) {
                self.save_preferences(window, cx);
                return;
            }
        }
        self.apply_appearance(window, cx);
        self.save_preferences(window, cx);
        if let Some(start) = started {
            Self::trace_next_frame("theme_apply_frame_ms", start, window);
        }
    }

    /// Linux: choosing the Omarchy card reads `current/` first, since the
    /// card may show a theme the desktop has left while nothing watched it,
    /// and applies only what that read finds: exactly one application when
    /// the read lands within [`OMARCHY_CHOICE_WAIT`]. A slower read (one that
    /// joins a switch still settling) lets the cached palette apply at the
    /// wait's end, and its own result then applies through `omarchy_changed`
    /// when it differs. A read that fails applies the fallback the card
    /// shows. `false` without the reader, when the choice applies at once.
    #[cfg(target_os = "linux")]
    fn choose_omarchy(
        &mut self,
        started: Option<std::time::Instant>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(read) = appearance::omarchy::read_now(cx) else {
            return false;
        };
        appearance::omarchy::follow(true, cx);
        self.omarchy_choice.made += 1;
        let choice = self.omarchy_choice.made;
        self.omarchy_choice.waiting = Some((choice, started));
        let wait = cx.background_executor().timer(OMARCHY_CHOICE_WAIT);
        cx.spawn_in(window, async move |this, cx| {
            futures::future::select(read, wait).await;
            this.update_in(cx, |this, window, cx| {
                this.apply_omarchy_choice(choice, window, cx)
            })
            .ok();
        })
        .detach();
        // The card shows as chosen, and Follow system as locked, at once.
        self.notify_settings_page(cx);
        cx.notify();
        true
    }

    /// Apply the Omarchy card's `choice` once its read landed or the wait
    /// ended, unless another choice has replaced it since.
    #[cfg(target_os = "linux")]
    fn apply_omarchy_choice(&mut self, choice: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some((waiting, started)) = self.omarchy_choice.waiting else {
            return;
        };
        if waiting != choice {
            return;
        }
        self.omarchy_choice.waiting = None;
        self.apply_appearance(window, cx);
        if let Some(start) = started {
            Self::trace_next_frame("theme_apply_frame_ms", start, window);
        }
    }

    fn save_default_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ui) = &self.settings_ui else {
            return;
        };
        let mut edited = self.settings.clone();
        edited.default_branch = ui.branch.read(cx).value().to_string();
        if let Err(error) = edited.validate() {
            self.operation_error = Some(format!("Default branch: {error:#}").into());
            cx.notify();
            return;
        }
        if self
            .operation_error
            .as_ref()
            .is_some_and(|error| error.starts_with("Default branch:"))
        {
            self.operation_error = None;
            cx.notify();
        }
        // A save that failed leaves the value it carried in use and on screen,
        // with the failure and Retry save beside it, as every setting's does:
        // a press then saves it again, as Retry save would, until a save
        // succeeds, even once another operation's error has replaced the
        // failure's (`DraftState::failed_save`). A press found nothing new
        // and did nothing, so Return in the field, which still shows the
        // value, was a dead key until another setting changed.
        let save_failed = self.settings_drafts.failed_save.as_ref() == Some(&self.settings);
        if edited == self.settings && !save_failed {
            return;
        }
        if edited != self.settings {
            self.settings = edited;
            self.hub.update(cx, |hub, cx| {
                hub.set_default_branch(self.settings.default_branch.clone(), cx)
            });
        }
        self.save_preferences(window, cx);
    }

    /// Saves the identity fields to the shown repository's Git
    /// configuration, refused on a marked tab, whose repository is the one
    /// read before the mark: where its `.git` came back before a read, the
    /// save wrote `user.name` and `user.email` there (security re-check of
    /// FU44-D3; decided 2026-11-11: an entry is offered only where it can
    /// act), as Apply profile… is refused there. Refused too wherever no
    /// identity is loaded for the repository shown
    /// ([`Self::loaded_identity`]), by Return in a field or a stale press as
    /// by the Button, and the fields are brought to that repository before
    /// they are read ([`Self::sync_identity_fields`]), so what is written
    /// was typed for it or read from it since its mark.
    pub(super) fn save_identity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.operation_busy.is_some() {
            return;
        }
        self.sync_identity_fields(window, cx);
        let Some(ui) = &self.settings_ui else {
            return;
        };
        let name = ui.identity_name.read(cx).value().trim().to_owned();
        let email = ui.identity_email.read(cx).value().trim().to_owned();
        let Some(unchanged) = self
            .loaded_identity()
            .map(|loaded| loaded.name == name && loaded.email == email)
        else {
            return;
        };
        if name.is_empty() || email.is_empty() {
            self.operation_error = Some("Enter both your Git name and email address.".into());
            cx.notify();
            return;
        }
        if unchanged {
            return;
        }
        self.write(
            WriteCommand::SetIdentity { name, email },
            "Saving repository identity…",
            window,
            cx,
        );
    }

    pub(super) fn render_columns_controls(
        &self,
        in_settings: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let host: Rc<dyn SettingsHost> = Rc::new(AppSettingsHost(cx.entity().downgrade()));
        gitturtle_settings_ui::settings::render_columns_controls(
            &host,
            &self.settings,
            &self.theme_editor,
            in_settings,
            cx,
        )
    }

    /// The picker: Light palettes, Dark palettes and, when any is saved, Your
    /// themes. Every card is the same element built from a palette, a name, a
    /// description and a readability count; a custom card describes its base
    /// and shows the warning glyph when its palette has findings.
    /// The picker card a selection marks: a selection naming a missing
    /// custom theme shows the default it resolves to; following the system
    /// marks no card.
    #[cfg(test)]
    pub(super) fn selected_theme_card(&self, cx: &App) -> Option<ThemeSelection> {
        gitturtle_settings_ui::settings::selected_theme_card(
            &self.settings,
            &self.custom_themes,
            cx,
        )
    }

    /// Whether the Omarchy theme is the selection this desktop honours
    /// (`ThemeSelection::on_desktop`), which Follow system never overrides:
    /// never without its reader, so the switch is never locked without a card.
    pub(super) fn follows_desktop_theme(&self, cx: &App) -> bool {
        gitturtle_settings_ui::settings::follows_desktop_theme(&self.settings, cx)
    }

    /// Set every picker card body's [`CardKey`] from the app's state and the
    /// applied palette. A body notifies only when its key changed, so this
    /// runs on every app notification while Settings is shown (the app's
    /// self-observer) and in every build of the page, and the frame that
    /// shows a change builds only the bodies it altered.
    pub(super) fn sync_theme_cards(&self, cx: &mut App) {
        gitturtle_settings_ui::settings::sync_theme_cards(
            self.theme_cards_ready,
            &self.settings,
            &self.custom_themes,
            &self.theme_editor,
            &self.theme_card_bodies,
            cx,
        );
    }

    /// The focus handle Settings control `id` tracks, the same in every
    /// frame, so the page can tell when the keyboard focuses it.
    pub(super) fn page_focus(&self, id: impl Into<ElementId>, cx: &mut App) -> FocusHandle {
        self.theme_editor.page().focus(id, cx)
    }
}

#[cfg(test)]
mod theme_apply_tests {
    use super::*;
    use crate::{split_diff::SplitPresentation, text::PatchPresentation};
    use core::prelude::v1::test;
    use std::{cell::RefCell, rc::Rc};

    fn comparison() -> Arc<Content> {
        let old = (0..200)
            .map(|row| format!("row {row}\n"))
            .collect::<String>();
        let new = old.replace("row 120\n", "row 120 turtle\n");
        let patch = "diff --git a/file.txt b/file.txt\n--- a/file.txt\n+++ b/file.txt\n@@ -120,3 +120,3 @@\n row 119\n-row 120\n+row 120 turtle\n row 121\n";
        let presentation = Arc::new(PatchPresentation::prepare(patch));
        let split = Some(Arc::new(SplitPresentation::prepare(
            &old,
            &new,
            &presentation,
        )));
        Arc::new(Content::Text {
            diagrams: None,
            markdown: None,
            table: None,
            structured: None,
            patch: patch.into(),
            old,
            new,
            presentation,
            split,
            split_partial: None,
            partial: None,
            partial_unavailable: None,
            lfs_missing: [false; 2],
            lfs_failed: [None; 2],
        })
    }

    fn settle(cx: &mut VisualTestContext) {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }

    /// A theme switch restyles the retained comparison in place. It must not
    /// submit a read, re-prepare content, replace an editor, or reset Find.
    /// The switches are real clicks on Settings theme cards, so they run the
    /// same `choose_theme` handler that `gitturtle.theme_apply_frame_ms` traces.
    #[gpui::test]
    fn theme_switch_submits_no_job_and_keeps_editor_and_find(cx: &mut TestAppContext) {
        // GitTurtle::new starts a real preferences worker; saves reply from it.
        cx.executor().allow_parking();
        crate::views::tests::init_app(cx);
        let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
        let output = captured.clone();
        let (_, cx) = cx.add_window_view(move |window, cx| {
            let app = cx.new(|cx| {
                GitTurtle::new(
                    None,
                    Preferences::default(),
                    repository_tabs::Session::default(),
                    activity::State::default(),
                    recovery_drafts::State::default(),
                    window,
                    cx,
                )
            });
            *output.borrow_mut() = Some(app.clone());
            gpui_kit::component::Root::new(app, window, cx)
        });
        let app = captured.borrow().as_ref().unwrap().clone();
        let content = comparison();
        // The comparison retains a split view beside the unified editor that
        // carries Find, as one does after the user has visited both modes.
        let (editor, split) = cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.mode = WorkspaceMode::Compare;
                app.content = Some(Arc::clone(&content));
                app.text_mode = TextMode::Split;
                app.ensure_editor(window, cx);
                app.text_mode = TextMode::Unified;
                app.ensure_editor(window, cx);
                let split = app.split_view.clone().expect("a retained split view");
                let editor = app.patch_editor.clone().expect("a retained patch editor");
                editor.update(cx, |editor, cx| {
                    editor.open_search(false, cx);
                    editor.set_search_query("row 12", false, cx);
                    editor.next_search_match(cx);
                    editor.next_search_match(cx);
                });
                app.show_settings(window, cx);
                (editor, split)
            })
        });
        settle(cx);
        let find = |cx: &mut VisualTestContext| {
            cx.read(|cx| {
                let session = editor.read(cx).search_session();
                (
                    session.open,
                    session.query.clone(),
                    session.matcher.matched_ranges().as_ref().clone(),
                    session.matcher.current_match_index(),
                )
            })
        };
        let before = find(cx);
        assert!(before.0, "Find is open before the switch");
        assert_eq!(before.2.len(), 3, "the patch has three `row 12` lines");
        assert!(before.3 > 0, "Find advanced past the first match");
        // Every read reaches the reader through its queue, whether or not
        // `GitTurtle::request` submits it, so the queue's own count is the
        // measure; the retained content `Arc` below proves nothing
        // re-prepared it.
        let submissions =
            |cx: &mut VisualTestContext| cx.read(|cx| app.read(cx).worker.submissions());
        let idle = submissions(cx);
        let initial = cx.read(|cx| app.read(cx).settings.theme);
        // Light palettes are the first rows of the picker, so their cards are
        // on screen without scrolling the Settings page.
        let choices = ThemeChoice::ALL
            .into_iter()
            .filter(|choice| {
                choice.is_light() && appearance::custom::ThemeSelection::BuiltIn(*choice) != initial
            })
            .take(2)
            .collect::<Vec<_>>();
        assert_eq!(choices.len(), 2);
        for choice in choices {
            let selector: &'static str = format!("settings-theme-{}", choice as usize).leak();
            let card = shown(cx, selector)
                .unwrap_or_else(|| panic!("{} theme card is rendered", choice.label()));
            cx.simulate_click(card.center(), Modifiers::default());
            settle(cx);
            assert_eq!(
                cx.read(|cx| app.read(cx).settings.theme),
                appearance::custom::ThemeSelection::BuiltIn(choice),
                "clicking the {} card chose it",
                choice.label()
            );
        }
        let submitted = submissions(cx) - idle;
        assert_eq!(
            submitted, 0,
            "a theme switch submitted {submitted} worker jobs"
        );
        cx.read(|cx| {
            let app = app.read(cx);
            assert_eq!(app.page, AppPage::Settings, "Settings stays open");
            assert!(Arc::ptr_eq(app.content.as_ref().unwrap(), &content));
            assert_eq!(
                app.patch_editor.as_ref().map(Entity::entity_id),
                Some(editor.entity_id())
            );
            assert_eq!(
                app.split_view.as_ref().map(Entity::entity_id),
                Some(split.entity_id())
            );
        });
        assert_eq!(find(cx), before, "Find query and matches survive");
        // The count is live: any submission moves it.
        cx.read(|cx| app.read(cx).worker.release_history());
        assert_eq!(submissions(cx), idle + 1);
    }
}

/// Your themes and picker cards as a real window draws them.
#[cfg(test)]
#[path = "settings_picker_tests.rs"]
mod picker_tests;

/// History's Columns panel, which keeps its controls off the title line.
#[cfg(test)]
mod columns_popover_tests {
    use super::*;
    use core::prelude::v1::test;
    /// before Settings centred its rows' controls on their titles' first
    /// lines: the steppers top their row and lie inside it, and the column
    /// list starts the panel's 0.75 rem gap below that row, at 13 and 18 pt
    /// in a 1,280 and a 461 px window. The title-line slot belongs beside a
    /// Settings row's title; in the panel it lifted the steppers above
    /// their row, 4.25 px at 13 pt and 6 px at 18 pt.
    #[gpui::test]
    async fn the_columns_popover_tops_its_steppers_on_their_row(cx: &mut TestAppContext) {
        let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
        let code = cx.read(|cx| app.read(cx).settings.code_text_size);
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.column_menu = true;
                cx.notify();
            })
        });
        crate::views::tests::settle(&app, cx).await;
        for width in [1280., 461.] {
            for interface in [13, 18] {
                let at = format!("{interface} pt at {width} px");
                cx.simulate_resize(size(px(width), px(1200.)));
                cx.update(|window, cx| {
                    app.update(cx, |app, cx| {
                        app.settings.interface_text_size = interface;
                        appearance::apply_text_sizes(interface, code, window, cx);
                        cx.notify();
                    })
                });
                crate::views::tests::settle(&app, cx).await;
                cx.update(|window, cx| window.draw(cx).clear(cx));
                let (Some(row), Some(steppers), Some(first)) = (
                    cx.debug_bounds("graph-spacing-row"),
                    cx.debug_bounds("graph-spacing-controls"),
                    cx.debug_bounds("history-column-row-0"),
                ) else {
                    panic!("{at}: the panel draws its graph lane spacing and columns");
                };
                let half = cx.update(|window, _| px(0.5 / window.scale_factor()));
                assert!(
                    steppers.top() == row.top() && steppers.bottom() <= row.bottom(),
                    "{at}: the steppers {steppers:?} do not top their row {row:?}"
                );
                let gap = appearance::ui_size(9.75);
                assert!(
                    (first.top() - row.bottom() - gap).abs() <= half,
                    "{at}: the column list starts at {:?}, not {gap:?} below the row's \
                     foot at {:?}",
                    first.top(),
                    row.bottom()
                );
            }
        }
    }
}

/// Linux: the Omarchy theme followed while More contrast is on.
#[cfg(all(test, target_os = "linux"))]
mod omarchy_contrast_tests {
    use super::picker_tests::{open_app, settle};
    use super::*;
    use core::prelude::v1::test;

    /// With More contrast on and the Omarchy theme selected, a reread that
    /// changes what the card shows but not its palette (`colors.toml` gone,
    /// so the card keeps Tokyo Night) applies nothing and the applied palette
    /// stays the adjusted mapping; a reread that changes the palette applies
    /// it once, adjusted. Compared raw with the adjusted global, every
    /// revision applied the theme again.
    #[gpui::test]
    fn an_omarchy_revision_under_more_contrast_applies_only_a_new_palette(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("current");
        std::fs::create_dir_all(root.join("theme")).unwrap();
        let colors = include_bytes!("../tests/fixtures/omarchy/tokyo-night.toml");
        std::fs::write(root.join("theme/colors.toml"), colors).unwrap();
        std::fs::write(root.join("theme.name"), "tokyo-night\n").unwrap();
        cx.update(|cx| drop(appearance::omarchy::install(Some(root.clone()), cx)));
        let (app, cx) = open_app(cx);
        settle(cx);
        let card = shown(cx, "settings-theme-omarchy").expect("the Omarchy card");
        cx.simulate_click(card.center(), Modifiers::default());
        settle(cx);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.increase_contrast = crate::preferences::DisplayChoice::On;
                native_accessibility::set_display_choices(&app.settings, cx);
                native_accessibility::sync_preferences(cx);
                app.show_display_preferences(None, window, cx);
            })
        });
        settle(cx);
        let shown_palette = |cx: &mut VisualTestContext| {
            cx.read(|cx| appearance::omarchy::card(cx).unwrap().palette)
        };
        let mapped = shown_palette(cx);
        assert_eq!(
            cx.read(|cx| app.read(cx).settings.theme),
            ThemeSelection::Omarchy
        );
        assert_eq!(cx.read(palette), mapped.with_more_contrast());
        let revision = |cx: &mut VisualTestContext| {
            cx.read(|cx| appearance::omarchy::card(cx).unwrap().revision)
        };
        let (before, applied) = (revision(cx), platform_polish::appearance_applications());

        std::fs::remove_file(root.join("theme/colors.toml")).unwrap();
        cx.update(|_, cx| appearance::omarchy::refresh(cx));
        settle(cx);
        assert!(revision(cx) > before, "the card takes a new revision");
        assert_eq!(shown_palette(cx), mapped, "the card keeps its palette");
        assert_eq!(
            platform_polish::appearance_applications(),
            applied,
            "an unchanged palette applies nothing"
        );
        assert_eq!(cx.read(palette), mapped.with_more_contrast());

        let latte = include_bytes!("../tests/fixtures/omarchy/catppuccin-latte.toml");
        std::fs::write(root.join("theme/colors.toml"), latte).unwrap();
        cx.update(|_, cx| appearance::omarchy::refresh(cx));
        settle(cx);
        let changed = shown_palette(cx);
        assert_ne!(changed, mapped, "the card shows the new palette");
        assert_eq!(
            platform_polish::appearance_applications() - applied,
            1,
            "a new palette applies once"
        );
        assert_eq!(cx.read(palette), changed.with_more_contrast());
    }
}

/// Settings' Reduce motion and Increase contrast rows as a real window
/// draws them.
#[cfg(test)]
mod display_row_tests {
    use super::picker_tests::{open_app, settle};
    use super::*;
    use core::prelude::v1::test;

    /// The focus handle of `setting`'s segment `index`, as the page tracks it.
    fn segment_focus(
        app: &Entity<GitTurtle>,
        setting: DisplaySetting,
        index: usize,
        cx: &mut VisualTestContext,
    ) -> FocusHandle {
        let page = cx.read(|cx| app.read(cx).theme_editor.page().clone());
        cx.update(|_, cx| page.focus((setting.key(), index), cx))
    }

    /// Where `selector` is drawn, for a test that expects it.
    fn drawn(cx: &mut VisualTestContext, selector: String) -> Bounds<Pixels> {
        let leaked: &'static str = selector.clone().leak();
        shown(cx, leaked).unwrap_or_else(|| panic!("{selector} is drawn"))
    }

    /// What the settings file on disk holds for `setting` once every save
    /// asked for so far has landed. A save is the preference writer's job on
    /// its own thread, which settling the window does not wait for: read at
    /// once, the file held the save before (hosted run 42696574651) or none.
    fn stored(
        app: &Entity<GitTurtle>,
        setting: DisplaySetting,
        cx: &mut VisualTestContext,
    ) -> serde_json::Value {
        crate::theme_editor::tests::drain_preference_writer(cx, app);
        let path = preferences::settings_path().expect("the test settings path");
        let stored: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).expect("a saved store")).expect("a store");
        let field = match setting {
            DisplaySetting::ReduceMotion => "reduce_motion",
            DisplaySetting::IncreaseContrast => "increase_contrast",
        };
        stored["settings"][field].clone()
    }

    /// A click on a segment, or Space on the focused one, selects its
    /// choice, saves it and applies it at once: Reduce motion On reduces
    /// the toolkit's motion, Off plays it; Increase contrast On applies the
    /// adjusted palette, once, and Off the theme's own, once. A press on the
    /// selected segment does nothing.
    #[gpui::test]
    fn a_click_or_space_selects_saves_and_applies(cx: &mut TestAppContext) {
        let (app, cx) = open_app(cx);
        cx.simulate_resize(size(px(1480.), px(9000.)));
        settle(cx);
        let own = cx.read(|cx| app.read(cx).effective_theme(cx).palette);
        let click = |cx: &mut VisualTestContext, setting: DisplaySetting, index: usize| {
            let segment = drawn(cx, format!("{}-{index}", setting.key()));
            cx.simulate_click(segment.center(), Modifiers::default());
            settle(cx);
        };
        let space = |cx: &mut VisualTestContext, setting: DisplaySetting, index: usize| {
            let focus = segment_focus(&app, setting, index, cx);
            cx.update(|window, cx| window.focus(&focus, cx));
            settle(cx);
            let space = Keystroke::parse("space").expect("a keystroke");
            cx.simulate_event(KeyDownEvent {
                keystroke: space.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(KeyUpEvent { keystroke: space });
            settle(cx);
        };
        let state = |cx: &mut VisualTestContext| {
            cx.read(|cx| {
                let app = app.read(cx);
                (
                    app.settings.reduce_motion,
                    app.settings.increase_contrast,
                    cx.reduce_motion(),
                    appearance::more_contrast(cx),
                    palette(cx),
                )
            })
        };
        let motion = DisplaySetting::ReduceMotion;
        let contrast = DisplaySetting::IncreaseContrast;
        let index = |choice: DisplayChoice| {
            DisplayChoice::ALL
                .iter()
                .position(|option| *option == choice)
                .unwrap()
        };
        // On macOS, following takes the Mac's own Increase Contrast: Off
        // there keeps the test independent of it.
        let unchosen = if cfg!(target_os = "macos") {
            DisplayChoice::Off
        } else {
            DisplayChoice::Follow
        };
        #[cfg(target_os = "macos")]
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.settings.increase_contrast = unchosen;
                native_accessibility::set_display_choices(&app.settings, cx);
            })
        });

        click(cx, motion, index(DisplayChoice::On));
        assert_eq!(
            state(cx),
            (DisplayChoice::On, unchosen, true, false, own),
            "a click on Reduce motion: On"
        );
        assert_eq!(stored(&app, motion, cx), "on");
        space(cx, motion, index(DisplayChoice::Off));
        assert_eq!(
            state(cx),
            (DisplayChoice::Off, unchosen, false, false, own),
            "Space on Reduce motion: Off"
        );
        assert_eq!(stored(&app, motion, cx), "off");

        let applied = platform_polish::appearance_applications();
        space(cx, contrast, index(DisplayChoice::On));
        assert_eq!(
            state(cx),
            (
                DisplayChoice::Off,
                DisplayChoice::On,
                false,
                true,
                own.with_more_contrast()
            ),
            "Space on Increase contrast: On"
        );
        assert_eq!(stored(&app, contrast, cx), "on");
        assert_eq!(platform_polish::appearance_applications() - applied, 1);
        click(cx, contrast, index(DisplayChoice::On));
        assert_eq!(
            platform_polish::appearance_applications() - applied,
            1,
            "the selected segment again applies nothing"
        );
        click(cx, contrast, index(DisplayChoice::Off));
        assert_eq!(
            state(cx),
            (DisplayChoice::Off, DisplayChoice::Off, false, false, own),
            "a click on Increase contrast: Off"
        );
        assert_eq!(stored(&app, contrast, cx), "off");
        assert_eq!(platform_polish::appearance_applications() - applied, 2);
        click(cx, contrast, index(DisplayChoice::Follow));
        assert_eq!(stored(&app, contrast, cx), "follow");
    }
}
