//! Host glue connecting [`gitturtle_settings_ui::theme_editor`] to [`GitTurtle`].

use crate::appearance::ThemeChoice;
use crate::appearance::custom::{CustomTheme, ImportedTheme, ResolvedTheme, ThemeSelection};
use crate::gpui::{
    self, AnyElement, App, Bounds, Context, FocusHandle, IntoElement as _, PathPromptOptions,
    Pixels, Styled as _, Task, WeakEntity, Window, canvas, px,
};
use crate::{
    AppPage, GitTurtle, Preferences, appearance, focus_ring, folder_picker, native_accessibility,
    preferences,
};
use gpui_kit::component::button::Button;
use std::{path::PathBuf, rc::Rc, time::Instant};

pub(crate) use gitturtle_settings_ui::theme_editor::*;

/// Above every dialog (`10 + layer`), popup (100) and tooltip (200) the
/// toolkit defers, so the probe sorts last among a frame's deferred draws.
const EDIT_TRACE_PRIORITY: usize = usize::MAX;

struct DirectHost<'a, 'b>(&'a mut GitTurtle, &'a mut Context<'b, GitTurtle>);

impl ThemeEditorSync for DirectHost<'_, '_> {
    fn app_cx(&mut self) -> &mut App {
        self.1
    }

    fn custom_themes(&self) -> Vec<CustomTheme> {
        self.0.custom_themes.clone()
    }

    fn settings_theme(&self) -> (ThemeSelection, bool) {
        (self.0.settings.theme, self.0.settings.follow_system)
    }

    fn effective_theme(&self) -> ResolvedTheme {
        self.0.effective_theme(self.1)
    }

    fn focus_ring(&self) -> focus_ring::FocusRing {
        self.0.focus_ring.clone()
    }

    fn page_focus(&mut self, id: &'static str) -> FocusHandle {
        self.0.page_focus(id, self.1)
    }

    fn on_settings_page(&self) -> bool {
        self.0.page == AppPage::Settings
    }

    fn apply_appearance(&mut self, window: &mut Window) {
        self.0.apply_appearance(window, self.1);
    }

    fn notify_settings_page(&mut self) {
        self.0.notify_settings_page(self.1);
    }

    fn with_state(&self, f: &mut dyn FnMut(&State, &App)) {
        f(&self.0.theme_editor, self.1);
    }

    fn with_state_mut(&mut self, f: &mut dyn FnMut(&mut State, &mut App)) {
        f(&mut self.0.theme_editor, self.1);
    }

    fn run_save_custom_themes(
        &mut self,
        themes: Vec<CustomTheme>,
    ) -> Task<Result<anyhow::Result<Vec<CustomTheme>>, ()>> {
        let response = self
            .0
            .preferences_writer
            .submit(move || Preferences::save_custom_themes(&themes));
        self.1.spawn(async move |_, _| {
            response
                .await
                .map(|res| res.map(|saved| saved.custom_themes))
                .map_err(|_| ())
        })
    }

    fn prompt_new_theme_path(
        &mut self,
        suggested_name: String,
        _window: &mut Window,
    ) -> Task<Result<Option<PathBuf>, String>> {
        let response = self
            .1
            .prompt_for_new_path(&preferences::home_directory(), Some(&suggested_name));
        self.1
            .spawn(async move |_, _| folder_picker::new_path(response).await)
    }

    fn prompt_import_theme_path(
        &mut self,
        _window: &mut Window,
    ) -> Task<Result<Option<PathBuf>, String>> {
        let response = self.1.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import theme".into()),
        });
        self.1.spawn(async move |_, _| {
            folder_picker::selected_path_for(folder_picker::Picker::File, response).await
        })
    }
}

#[derive(Clone)]
pub(crate) struct AppThemeEditorHost(pub(crate) WeakEntity<GitTurtle>);

impl ThemeEditorHost for AppThemeEditorHost {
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
        _window: &mut Window,
        cx: &mut App,
    ) {
        let _ = self.0.update(cx, |app, cx| {
            app.settings.theme = theme;
            app.settings.follow_system = follow_system;
            cx.notify();
        });
    }

    fn effective_theme(&self, cx: &App) -> ResolvedTheme {
        self.0
            .read_with(cx, |app, cx| app.effective_theme(cx))
            .unwrap_or_else(|_| ResolvedTheme::built_in(ThemeChoice::default()))
    }

    fn focus_ring(&self, cx: &App) -> focus_ring::FocusRing {
        self.0
            .read_with(cx, |app, _| app.focus_ring.clone())
            .unwrap_or_default()
    }

    fn page_focus(&self, id: &'static str, cx: &mut App) -> FocusHandle {
        let Ok(page) = self
            .0
            .read_with(cx, |app, _| app.theme_editor.page().clone())
        else {
            return cx.focus_handle();
        };
        page.focus(id, cx)
    }

    fn app_focus(&self, cx: &App) -> FocusHandle {
        self.0
            .read_with(cx, |app, _| app.app_focus.clone())
            .unwrap_or_else(|_| cx.focus_handle())
    }

    fn on_settings_page(&self, cx: &App) -> bool {
        self.0
            .read_with(cx, |app, _| app.page == AppPage::Settings)
            .unwrap_or(false)
    }

    fn apply_appearance(&self, window: &mut Window, cx: &mut App) {
        let _ = self
            .0
            .update(cx, |app, cx| app.apply_appearance(window, cx));
    }

    fn notify_settings_page(&self, cx: &mut App) {
        let Ok(id) = self.0.read_with(cx, |app, _| {
            app.settings_ui.as_ref().map(|ui| ui.page.entity_id())
        }) else {
            return;
        };
        if let Some(id) = id {
            App::notify(cx, id);
        }
    }

    fn save_preferences(&self, window: &mut Window, cx: &mut App) {
        let _ = self
            .0
            .update(cx, |app, cx| app.save_preferences(window, cx));
    }

    fn keep_in_view_bounds(
        &self,
        handles: Vec<Option<FocusHandle>>,
        bounds: Vec<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let room = appearance::button_ring_room(cx);
        let Ok(page) = self
            .0
            .read_with(cx, |app, _| app.theme_editor.page().clone())
        else {
            return;
        };
        page.controls(handles, room)(bounds, window, cx);
    }

    fn with_state(&self, cx: &App, f: &mut dyn FnMut(&State, &App)) {
        let _ = self.0.read_with(cx, |app, cx| f(&app.theme_editor, cx));
    }

    fn with_state_mut(&self, cx: &mut App, f: &mut dyn FnMut(&mut State, &mut App)) {
        let _ = self.0.update(cx, |app, cx| f(&mut app.theme_editor, cx));
    }

    fn run_save_custom_themes(
        &self,
        themes: Vec<CustomTheme>,
        cx: &mut App,
    ) -> Task<Result<anyhow::Result<Vec<CustomTheme>>, ()>> {
        let Ok(response) = self.0.read_with(cx, |app, _| {
            app.preferences_writer
                .submit(move || Preferences::save_custom_themes(&themes))
        }) else {
            return Task::ready(Err(()));
        };
        cx.spawn(async move |_| {
            response
                .await
                .map(|res| res.map(|saved| saved.custom_themes))
                .map_err(|_| ())
        })
    }

    fn prompt_new_theme_path(
        &self,
        suggested_name: String,
        _window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<PathBuf>, String>> {
        let response =
            cx.prompt_for_new_path(&preferences::home_directory(), Some(&suggested_name));
        cx.spawn(async move |_| folder_picker::new_path(response).await)
    }

    fn run_export_job(
        &self,
        document: PathBuf,
        bytes: Vec<u8>,
        cx: &mut App,
    ) -> Task<Result<anyhow::Result<()>, ()>> {
        let Ok(job) = self.0.read_with(cx, |app, _| {
            app.preferences_writer
                .submit(move || preferences::write_exported_document(&document, &bytes))
        }) else {
            return Task::ready(Err(()));
        };
        cx.spawn(async move |_| job.await.map_err(|_| ()))
    }

    fn prompt_import_theme_path(
        &self,
        _window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<PathBuf>, String>> {
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import theme".into()),
        });
        cx.spawn(async move |_| {
            folder_picker::selected_path_for(folder_picker::Picker::File, response).await
        })
    }

    fn run_import_job(
        &self,
        path: PathBuf,
        cx: &mut App,
    ) -> Task<Result<anyhow::Result<Result<ImportedTheme, String>>, ()>> {
        let Ok(job) = self.0.read_with(cx, |app, _| {
            app.preferences_writer.submit(move || {
                Ok(read_theme_document(&path).and_then(|bytes| CustomTheme::from_document(&bytes)))
            })
        }) else {
            return Task::ready(Err(()));
        };
        cx.spawn(async move |_| job.await.map_err(|_| ()))
    }

    #[cfg(test)]
    fn record_theme_header_actions(
        &self,
        names: &[(String, String)],
        tooltips: &[(String, String); 2],
        cx: &App,
    ) {
        let _ = self.0.read_with(cx, |app, _| {
            let mut recorded = app.theme_action_names.borrow_mut();
            recorded.clear();
            recorded.extend(names.iter().cloned());
            *app.theme_action_tooltips.borrow_mut() = tooltips.clone();
        });
    }

    #[cfg(test)]
    fn extend_theme_row_action_names(&self, names: &[(String, String)], cx: &App) {
        let _ = self.0.read_with(cx, |app, _| {
            app.theme_action_names
                .borrow_mut()
                .extend(names.iter().cloned());
        });
    }

    fn build_base_menu(&self, button: Button, build: BaseMenuBuilder) -> AnyElement {
        use native_accessibility::AppMenu as _;
        button
            .app_menu(move |menu, window, cx| build(menu, window, cx))
            .into_any_element()
    }
}

impl GitTurtle {
    /// Open the editor for a new theme (`None`) or the saved theme `editing`.
    #[cfg(test)]
    pub(super) fn open_theme_editor(
        &mut self,
        editing: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host: Rc<dyn ThemeEditorHost> = Rc::new(AppThemeEditorHost(cx.entity().downgrade()));
        let mut sync = DirectHost(self, cx);
        open_theme_editor_with(&mut sync, &host, editing, window);
    }

    /// Drop the draft and re-apply the saved selection.
    #[cfg(test)]
    pub(super) fn close_theme_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut sync = DirectHost(self, cx);
        close_theme_editor_with(&mut sync, window);
    }

    /// The end of `gitturtle.theme_edit_frame_ms`: a zero-size element the
    /// root render defers above the dialog layer (and every popup and
    /// tooltip), so its paint is the last thing `Window::draw` paints in the
    /// first frame drawn after the handler applied the draft, whether the
    /// platform's frame tick draws it or `Window::dispatch_key_event` draws
    /// the dirty window before the next key.
    pub(super) fn edit_trace_probe(&self, started: Instant, cx: &Context<Self>) -> AnyElement {
        #[cfg(test)]
        let owner = cx.entity().downgrade();
        #[cfg(not(test))]
        let _ = cx;
        gpui::deferred(
            canvas(
                |_, _, _| (),
                move |_, _, _window, _cx| {
                    let ended = Instant::now();
                    if gitturtle_ui::trace_enabled() {
                        eprintln!(
                            "gitturtle.theme_edit_frame_ms={:.3}",
                            (ended - started).as_secs_f64() * 1000.
                        );
                    }
                    #[cfg(test)]
                    {
                        let _ = owner.update(_cx, |this, _| {
                            let draw = this.draws.len();
                            this.theme_editor.edit_traces.push(EditTrace {
                                started,
                                ended,
                                draw,
                            });
                        });
                    }
                },
            )
            .w(px(0.))
            .h(px(0.)),
        )
        .with_priority(EDIT_TRACE_PRIORITY)
        .into_any_element()
    }

    /// Tab (`forward`) and Shift-Tab in Settings, tried before the toolkit's
    /// tab order.
    pub(super) fn tab_theme_rows(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut sync = DirectHost(self, cx);
        tab_theme_rows_with(&mut sync, forward, window)
    }

    /// Ask before deleting a saved theme, naming it and what happens when it is
    /// active.
    #[cfg(test)]
    pub(super) fn confirm_delete_theme(
        &mut self,
        id: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host: Rc<dyn ThemeEditorHost> = Rc::new(AppThemeEditorHost(cx.entity().downgrade()));
        let mut sync = DirectHost(self, cx);
        confirm_delete_theme_with(&mut sync, &host, id, window);
    }

    /// After a delete, New theme… takes keyboard focus.
    pub(super) fn return_focus_after_delete(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host: Rc<dyn ThemeEditorHost> = Rc::new(AppThemeEditorHost(cx.entity().downgrade()));
        let mut sync = DirectHost(self, cx);
        return_focus_after_delete_with(&mut sync, &host, window);
    }

    #[cfg(test)]
    pub(super) fn export_custom_theme(
        &mut self,
        id: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host: Rc<dyn ThemeEditorHost> = Rc::new(AppThemeEditorHost(cx.entity().downgrade()));
        let mut sync = DirectHost(self, cx);
        export_custom_theme_with(&mut sync, &host, id, window);
    }

    #[cfg(test)]
    pub(super) fn import_custom_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let host: Rc<dyn ThemeEditorHost> = Rc::new(AppThemeEditorHost(cx.entity().downgrade()));
        let mut sync = DirectHost(self, cx);
        import_custom_theme_with(&mut sync, &host, window);
    }
}

#[cfg(test)]
#[path = "theme_editor_tests/mod.rs"]
pub(crate) mod tests;
