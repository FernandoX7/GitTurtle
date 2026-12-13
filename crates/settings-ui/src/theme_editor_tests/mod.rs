use super::*;
use crate::settings_widgets;
use appearance::{PaletteExt as _, ResolvedThemeExt as _};
use core::prelude::v1::test;
use gpui::accesskit;
use gpui_kit::component::{Root, color_picker::ColorPickerState, input::InputState};
use std::{cell::RefCell, path::PathBuf, rc::Rc};

pub(super) use gitturtle_ui::{
    a11y::{clips_children, written},
    focus_reveal::FocusReveal,
    image_lifetime,
    operations::SerialExecutor,
    test_support::{draw, painted_outlines, painted_over},
};

mod cards_and_accessibility;
mod focus_and_navigation;
mod live_preview_and_save;
mod popovers_and_pickers;
#[path = "../settings_picker_tests.rs"]
mod settings_picker_tests;

/// An export notice's path, clamped from the front, starts between whole
/// grapheme clusters: a letter with its combining marks, a ZWJ emoji
/// sequence or a flag at the cut is left out whole rather than split.
#[test]
fn a_written_path_starts_between_whole_grapheme_clusters() {
    use gitturtle_theme::text_cut::test_support::{CLUSTERS, assert_whole_suffix};
    let most = custom::MAX_MESSAGE_FRAGMENT_CHARS;
    for (case, cluster) in CLUSTERS {
        for inside in 1..cluster.chars().count() {
            let tail = "s".repeat(most - inside);
            let text = format!("/home/{cluster}{tail}");
            let shown = super::written_path_text(std::path::Path::new(&text));
            let kept = shown.strip_prefix('…').expect("a clamped path");
            assert_whole_suffix(&text, kept, case);
            assert_eq!(kept, tail, "{case}");
        }
    }
}

pub(super) struct TestApp {
    pub(super) custom_themes: Vec<CustomTheme>,
    pub(super) settings: preferences::AppSettings,
    pub(super) theme_editor: State,
    pub(super) focus_ring: focus_ring::FocusRing,
    pub(super) app_focus: FocusHandle,
    pub(super) first_focus: FocusHandle,
    pub(super) after_focus: FocusHandle,
    pub(super) behind_stops: Vec<FocusHandle>,
    pub(super) on_settings: bool,
    pub(super) settings_page: Entity<TestSettingsPage>,
    pub(super) preferences_writer: SerialExecutor,
    pub(super) draws: Vec<Palette>,
    pub(super) page_renders: usize,
}

pub(super) struct TestSettingsPage {
    app: WeakEntity<TestApp>,
}

impl TestApp {
    fn new(cx: &mut Context<Self>) -> Self {
        let app_focus = cx.focus_handle();
        let first_focus = cx.focus_handle();
        let after_focus = cx.focus_handle();
        let behind_stops = (0..110).map(|_| cx.focus_handle().tab_stop(true)).collect();
        let weak = cx.entity().downgrade();
        let settings_page = cx.new(|_| TestSettingsPage { app: weak });
        let preferences_writer = SerialExecutor::new("test-preferences-writer");
        Self {
            custom_themes: Vec::new(),
            settings: preferences::AppSettings::default(),
            theme_editor: State::default(),
            focus_ring: focus_ring::FocusRing::default(),
            app_focus,
            first_focus,
            after_focus,
            behind_stops,
            on_settings: true,
            settings_page,
            preferences_writer,
            draws: Vec::new(),
            page_renders: 0,
        }
    }

    pub(super) fn effective_theme(&self, _cx: &App) -> ResolvedTheme {
        match self.settings.theme {
            ThemeSelection::BuiltIn(choice) => ResolvedTheme::built_in(choice),
            ThemeSelection::Custom(id) => self
                .custom_themes
                .iter()
                .find(|theme| theme.id == id)
                .map_or_else(
                    || ResolvedTheme::built_in(ThemeChoice::default()),
                    |theme| ResolvedTheme {
                        selection: self.settings.theme,
                        palette: theme.palette,
                        is_light: theme.base.is_light(),
                    },
                ),
            ThemeSelection::Omarchy => ResolvedTheme::built_in(ThemeChoice::default()),
        }
    }

    pub(super) fn apply_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.theme_editor.preview() {
            Some(draft) => draft.apply(draft.is_light(), None, cx),
            None => self.effective_theme(cx).apply(None, cx),
        }
        appearance::sync_text_sizes(
            self.settings.interface_text_size,
            self.settings.code_text_size,
            window,
            cx,
        );
        self.notify_settings_page(cx);
        cx.notify();
    }

    pub(super) fn set_custom_themes(&mut self, themes: Vec<CustomTheme>, cx: &mut Context<Self>) {
        self.custom_themes = themes;
        self.theme_editor.retain_row_focus(&self.custom_themes);
        self.notify_settings_page(cx);
        cx.notify();
    }

    pub(super) fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.on_settings {
            self.on_settings = true;
            self.theme_editor.settings_entered();
        }
        self.focus_ring.mark(window);
        window.focus(&self.first_focus, cx);
        self.notify_settings_page(cx);
        cx.notify();
    }

    pub(super) fn show_projects(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.on_settings = false;
        self.notify_settings_page(cx);
        cx.notify();
    }

    pub(super) fn page_focus(&self, id: &'static str, cx: &mut App) -> FocusHandle {
        self.theme_editor.page().focus(id, cx)
    }

    pub(super) fn open_theme_editor(
        &mut self,
        editing: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host: Rc<dyn ThemeEditorHost> = Rc::new(cx.entity().downgrade());
        let mut sync = DirectHost(self, cx);
        open_theme_editor_with(&mut sync, &host, editing, window);
    }

    pub(super) fn confirm_delete_theme(
        &mut self,
        id: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host: Rc<dyn ThemeEditorHost> = Rc::new(cx.entity().downgrade());
        let mut sync = DirectHost(self, cx);
        confirm_delete_theme_with(&mut sync, &host, id, window);
    }

    pub(super) fn delete_custom_theme(
        &mut self,
        id: u32,
        previous: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host: Rc<dyn ThemeEditorHost> = Rc::new(cx.entity().downgrade());
        let mut sync = DirectHost(self, cx);
        delete_custom_theme_with(&mut sync, &host, id, previous, window);
    }

    pub(super) fn import_custom_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let host: Rc<dyn ThemeEditorHost> = Rc::new(cx.entity().downgrade());
        let mut sync = DirectHost(self, cx);
        import_custom_theme_with(&mut sync, &host, window);
    }

    pub(super) fn notify_settings_page(&mut self, cx: &mut App) {
        self.settings_page.update(cx, |_, cx| cx.notify());
    }

    pub(super) fn theme_transfer_busy(&self) -> bool {
        self.theme_editor.transfer_pending() || self.theme_editor.save_pending()
    }
}

struct DirectHost<'a, 'b>(&'a mut TestApp, &'a mut Context<'b, TestApp>);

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
        self.0.on_settings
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
            .submit(move || preferences::Preferences::save_custom_themes(&themes));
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
        self.1.spawn(async move |_, _| match response.await {
            Ok(Ok(path)) => Ok(path),
            Ok(Err(error)) => Err(format!(
                "Could not choose where to save.\nDetails: {error:#}"
            )),
            Err(_) => Err("The file picker closed unexpectedly.".into()),
        })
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
        self.1.spawn(async move |_, _| match response.await {
            Ok(Ok(Some(mut paths))) => Ok(paths.drain(..).next()),
            Ok(Ok(None)) => Ok(None),
            Ok(Err(error)) => Err(format!("Could not choose a file.\nDetails: {error:#}")),
            Err(_) => Err("The file picker closed unexpectedly.".into()),
        })
    }
}

impl ThemeEditorHost for WeakEntity<TestApp> {
    fn custom_themes(&self, cx: &App) -> Vec<CustomTheme> {
        self.read_with(cx, |app, _| app.custom_themes.clone())
            .unwrap_or_default()
    }

    fn set_custom_themes(&self, themes: Vec<CustomTheme>, cx: &mut App) {
        let _ = self.update(cx, |app, cx| {
            app.set_custom_themes(themes, cx);
        });
    }

    fn settings_theme(&self, cx: &App) -> (ThemeSelection, bool) {
        self.read_with(cx, |app, _| {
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
        let _ = self.update(cx, |app, cx| {
            app.settings.theme = theme;
            app.settings.follow_system = follow_system;
            cx.notify();
        });
    }

    fn effective_theme(&self, cx: &App) -> ResolvedTheme {
        self.read_with(cx, |app, cx| app.effective_theme(cx))
            .unwrap_or_else(|_| ResolvedTheme::built_in(ThemeChoice::default()))
    }

    fn focus_ring(&self, cx: &App) -> focus_ring::FocusRing {
        self.read_with(cx, |app, _| app.focus_ring.clone())
            .unwrap_or_default()
    }

    fn page_focus(&self, id: &'static str, cx: &mut App) -> FocusHandle {
        self.update(cx, |app, cx| app.page_focus(id, cx))
            .unwrap_or_else(|_| cx.focus_handle())
    }

    fn app_focus(&self, cx: &App) -> FocusHandle {
        self.read_with(cx, |app, _| app.app_focus.clone())
            .unwrap_or_else(|_| cx.focus_handle())
    }

    fn on_settings_page(&self, cx: &App) -> bool {
        self.read_with(cx, |app, _| app.on_settings)
            .unwrap_or(false)
    }

    fn apply_appearance(&self, window: &mut Window, cx: &mut App) {
        let _ = self.update(cx, |app, cx| app.apply_appearance(window, cx));
    }

    fn notify_settings_page(&self, cx: &mut App) {
        let _ = self.update(cx, |app, cx| app.notify_settings_page(cx));
    }

    fn save_preferences(&self, _window: &mut Window, cx: &mut App) {
        let Ok(job) = self.update(cx, |app, _| {
            let settings = app.settings.clone();
            app.preferences_writer
                .submit(move || preferences::Preferences::save_settings(&settings).map(|_| ()))
        }) else {
            return;
        };
        cx.spawn(async move |_| {
            let _ = job.await;
        })
        .detach();
    }

    fn keep_in_view_bounds(
        &self,
        handles: Vec<Option<FocusHandle>>,
        bounds: Vec<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let room = appearance::button_ring_room(cx);
        let _ = self.update(cx, |app, cx| {
            app.theme_editor.page().controls(handles, room)(bounds, window, cx);
        });
    }

    fn with_state(&self, cx: &App, f: &mut dyn FnMut(&State, &App)) {
        let _ = self.read_with(cx, |app, cx| f(&app.theme_editor, cx));
    }

    fn with_state_mut(&self, cx: &mut App, f: &mut dyn FnMut(&mut State, &mut App)) {
        let _ = self.update(cx, |app, cx| f(&mut app.theme_editor, cx));
    }

    fn run_save_custom_themes(
        &self,
        themes: Vec<CustomTheme>,
        cx: &mut App,
    ) -> Task<Result<anyhow::Result<Vec<CustomTheme>>, ()>> {
        let Ok(response) = self.read_with(cx, |app, _| {
            app.preferences_writer
                .submit(move || preferences::Preferences::save_custom_themes(&themes))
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
        cx.spawn(async move |_| match response.await {
            Ok(Ok(path)) => Ok(path),
            Ok(Err(error)) => Err(format!(
                "Could not choose where to save.\nDetails: {error:#}"
            )),
            Err(_) => Err("The file picker closed unexpectedly.".into()),
        })
    }

    fn run_export_job(
        &self,
        document: PathBuf,
        bytes: Vec<u8>,
        cx: &mut App,
    ) -> Task<Result<anyhow::Result<()>, ()>> {
        let Ok(job) = self.read_with(cx, |app, _| {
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
        cx.spawn(async move |_| match response.await {
            Ok(Ok(Some(mut paths))) => Ok(paths.drain(..).next()),
            Ok(Ok(None)) => Ok(None),
            Ok(Err(error)) => Err(format!("Could not choose a file.\nDetails: {error:#}")),
            Err(_) => Err("The file picker closed unexpectedly.".into()),
        })
    }

    fn run_import_job(
        &self,
        path: PathBuf,
        cx: &mut App,
    ) -> Task<Result<anyhow::Result<Result<ImportedTheme, String>>, ()>> {
        let Ok(job) = self.read_with(cx, |app, _| {
            app.preferences_writer.submit(move || {
                Ok(read_theme_document(&path).and_then(|bytes| CustomTheme::from_document(&bytes)))
            })
        }) else {
            return Task::ready(Err(()));
        };
        cx.spawn(async move |_| job.await.map_err(|_| ()))
    }

    fn build_base_menu(&self, button: Button, build: BaseMenuBuilder) -> AnyElement {
        TestBaseDropdown { button, build }.into_any_element()
    }
}

#[derive(IntoElement)]
struct TestBaseDropdown {
    button: Button,
    build: BaseMenuBuilder,
}

impl RenderOnce for TestBaseDropdown {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui_kit::{base::ElementExt as _, component::menu::DropdownMenu as _};
        let room_for = |trigger: Bounds<Pixels>, window: &Window, cx: &App| {
            let edge = gpui_kit::component::POPOVER_EDGE_WIDTH;
            let gap = gpui_kit::component::popup_offset(window, cx);
            let foot = status_bar_top_pos(window) - px(8.) - edge;
            let top = window.client_inset().unwrap_or_default() + px(8.) + edge;
            let below = foot - trigger.bottom() - gap;
            let above = trigger.top() - gap - top;
            let floor = appearance::ui_size(64.);
            if below >= floor || below >= above {
                (gpui::Anchor::TopLeft, below.max(px(0.)))
            } else {
                (gpui::Anchor::BottomLeft, above)
            }
        };
        let anchor = window
            .use_keyed_state(SharedString::from("test-base-menu-anchor"), cx, |_, _| {
                Rc::new(std::cell::Cell::new(None::<Bounds<Pixels>>))
            })
            .read(cx)
            .clone();
        let painted = anchor.clone();
        let corner = anchor
            .get()
            .map(|trigger| room_for(trigger, window, cx).0)
            .unwrap_or(gpui::Anchor::TopLeft);
        let build = self.build;
        self.button
            .on_prepaint(move |bounds, _, _| painted.set(Some(bounds)))
            .dropdown_menu_with_anchor(corner, move |menu, window, cx| {
                let mut menu = build(menu, window, cx);
                if let Some((_, room)) = anchor.get().map(|trigger| room_for(trigger, window, cx)) {
                    menu = menu.max_h(room).scrollable(true);
                }
                menu
            })
    }
}

impl Render for TestSettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Ok(page) = self.app.update(cx, |app, _| {
            app.page_renders += 1;
            (
                app.on_settings,
                app.theme_editor.page().clone(),
                app.first_focus.clone(),
                app.after_focus.clone(),
                app.behind_stops.clone(),
            )
        }) else {
            return div().into_any_element();
        };
        let (on_settings, reveal, first_focus, after_focus, behind_stops) = page;
        if !on_settings {
            return div()
                .flex_1()
                .min_h_0()
                .child("Projects")
                .into_any_element();
        }
        reveal.reveal(window, cx);
        let host: Rc<dyn ThemeEditorHost> = Rc::new(self.app.clone());
        let room = appearance::button_ring_room(cx);
        clips_children(
            div()
                .on_children_prepainted(reveal.observe())
                .id("settings-scroll")
                .debug_selector(|| "settings-scroll".into())
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(reveal.scroll())
                .p_6()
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
                                .on_children_prepainted(
                                    reveal.controls(vec![Some(first_focus.clone())], room),
                                )
                                .child(
                                    button("first-control", "Settings", "", false)
                                        .track_focus(&first_focus),
                                ),
                        )
                        .child(div().h(px(760.)))
                        .child(YourThemesCard::new(host))
                        .child(
                            div()
                                .on_children_prepainted(
                                    reveal.controls(vec![Some(after_focus.clone())], room),
                                )
                                .child(
                                    button("after-card", "After", "", false)
                                        .track_focus(&after_focus),
                                ),
                        )
                        .child(div().flex().flex_wrap().children(
                            behind_stops.iter().enumerate().map(|(index, handle)| {
                                div()
                                    .id(("behind-stop", index))
                                    .track_focus(handle)
                                    .tab_stop(true)
                                    .w(px(8.))
                                    .h(px(8.))
                            }),
                        ))
                        .child(div().h(px(1200.))),
                ),
        )
        .into_any_element()
    }
}

impl Render for TestApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draws.push(palette(cx));
        self.theme_editor.edit_started.take();
        self.focus_ring.begin_frame(window, cx);
        let p = palette(cx);
        let host: Rc<dyn ThemeEditorHost> = Rc::new(cx.entity().downgrade());
        {
            let mut sync = DirectHost(self, cx);
            return_focus_after_delete_with(&mut sync, &host, window);
        }

        div()
            .size_full()
            .key_context(SETTINGS_CONTEXT)
            .on_action(cx.listener(move |this, _: &NextThemeAction, window, cx| {
                let mut sync = DirectHost(this, cx);
                tab_theme_rows_with(&mut sync, true, window);
            }))
            .on_action(
                cx.listener(move |this, _: &PreviousThemeAction, window, cx| {
                    let mut sync = DirectHost(this, cx);
                    tab_theme_rows_with(&mut sync, false, window);
                }),
            )
            .flex()
            .flex_col()
            .bg(rgb(p.canvas))
            .text_color(rgb(p.text))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(self.settings_page.clone()),
            )
            .child(self.focus_ring.pointer_listener())
            .child(
                div()
                    .w_full()
                    .h(appearance::ui_size(STATUS_BAR_HEIGHT))
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.panel)),
            )
    }
}

pub(super) fn init_test_env(cx: &mut TestAppContext) {
    preferences::fresh_test_settings_directory();
    cx.update(|cx| {
        gpui_kit::init(cx);
        image_lifetime::init(cx);
        gpui_kit::component::dialog::set_dialog_side_room(cx, gitturtle_ui::dialog_ghost_room);
        gpui_kit::base::set_popup_bottom_inset(cx, |window| {
            window.viewport_size().height
                - (status_bar_top_pos(window) - px(8.) - gpui_kit::component::POPOVER_EDGE_WIDTH)
        });
    });
}

fn status_bar_top_pos(window: &Window) -> Pixels {
    super::status_bar_top(window)
}

pub(super) fn open_app(cx: &mut TestAppContext) -> (Entity<TestApp>, &mut VisualTestContext) {
    cx.executor().allow_parking();
    init_test_env(cx);
    cx.update(|cx| {
        super::init(cx);
    });
    let captured: Rc<RefCell<Option<Entity<TestApp>>>> = Default::default();
    let output = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(TestApp::new);
        *output.borrow_mut() = Some(app.clone());
        Root::new(app, window, cx)
    });
    let app = captured.borrow().as_ref().expect("TestApp created").clone();
    // Tall enough that the Your themes card is on screen without scrolling.
    cx.simulate_resize(size(px(1440.), px(2400.)));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.apply_appearance(window, cx);
            app.show_settings(window, cx);
        })
    });
    settle(cx);
    (app, cx)
}

pub(super) fn settle(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
}

/// Exactly one draw, as the window's next frame after an input.
pub(super) fn draw_once(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

pub(super) fn bounds(cx: &mut VisualTestContext, selector: String) -> Bounds<Pixels> {
    let selector: &'static str = selector.leak();
    settings_widgets::shown(cx, selector).unwrap_or_else(|| panic!("{selector} is rendered"))
}

/// Deliver the next frame (and its coalesced preview), then draw.
pub(super) fn next_frame(cx: &mut VisualTestContext) -> usize {
    let ran = cx.update(|window, cx| window.simulate_next_frame(cx));
    settle(cx);
    ran
}

/// Settle a transfer whose dialog was answered: while the card waits for
/// the real preference writer thread, let it answer, then handle the reply.
pub(super) fn finish_transfer(cx: &mut VisualTestContext, app: &Entity<TestApp>) {
    settle(cx);
    for _ in 0..2 {
        if !cx.read(|cx| app.read(cx).theme_transfer_busy()) {
            return;
        }
        cx.read(|cx| app.read(cx).preferences_writer.drain());
        settle(cx);
    }
}

pub(super) fn wait_for(
    cx: &mut VisualTestContext,
    app: &Entity<TestApp>,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    for round in 0..=WRITER_ROUNDS {
        settle(cx);
        if done(cx) {
            return;
        }
        if round < WRITER_ROUNDS {
            cx.read(|cx| app.read(cx).preferences_writer.drain());
        }
    }
    panic!("the preference writer answered, but not as expected");
}

const WRITER_ROUNDS: usize = 4;

pub(super) fn assert_at_rest(cx: &mut VisualTestContext, selector: &str) {
    let before = bounds(cx, selector.into());
    draw_once(cx);
    assert_eq!(
        bounds(cx, selector.into()),
        before,
        "{selector} moved between frames"
    );
}

pub(super) fn open_at_rest(cx: &mut TestAppContext) -> (Entity<TestApp>, &mut VisualTestContext) {
    let (app, cx) = open_app(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    (app, cx)
}

pub(super) fn form(cx: &mut VisualTestContext, app: &Entity<TestApp>) -> Entity<ThemeForm> {
    cx.read(|cx| app.read(cx).theme_editor.form.clone())
        .expect("the theme editor is open")
}

pub(super) fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds =
        settings_widgets::shown(cx, selector).unwrap_or_else(|| panic!("{selector} is rendered"));
    cx.simulate_click(bounds.center(), Modifiers::default());
    settle(cx);
}

pub(super) fn type_hex(
    cx: &mut VisualTestContext,
    form: &Entity<ThemeForm>,
    kind: TokenKind,
    text: &str,
) {
    let input = cx.read(|cx| form.read(cx).row(kind).hex.clone());
    cx.update(|window, cx| {
        input.update(cx, |input, cx| input.set_value("", window, cx));
        input.read(cx).focus_handle(cx).focus(window, cx);
    });
    settle(cx);
    cx.simulate_input(text);
    settle(cx);
}

/// A full key press: GPUI's Enter and Space click needs the key up.
pub(super) fn press(cx: &mut VisualTestContext, key: &str) {
    let keystroke =
        Keystroke::parse_with_os(key, crate::shortcuts::host_os()).expect("a keystroke");
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
    settle(cx);
}

pub(super) fn native_frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

pub(super) fn key_frame<R>(
    cx: &mut VisualTestContext,
    key: &str,
    observe: impl FnOnce(&mut Window, &mut App) -> R,
) -> R {
    key_frames(cx, key, |_, _| (), observe).1
}

pub(super) fn key_frames<D, U>(
    cx: &mut VisualTestContext,
    key: &str,
    down: impl FnOnce(&mut Window, &mut App) -> D,
    up: impl FnOnce(&mut Window, &mut App) -> U,
) -> (D, U) {
    fn frame(window: &mut Window, cx: &mut App) {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    }
    let keystroke =
        Keystroke::parse_with_os(key, crate::shortcuts::host_os()).expect("a keystroke");
    let observed = cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        );
        frame(window, cx);
        let down = down(window, cx);
        window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        frame(window, cx);
        (down, up(window, cx))
    });
    cx.run_until_parked();
    observed
}

pub(super) fn wait_without_drawing(
    cx: &mut VisualTestContext,
    app: &Entity<TestApp>,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    for round in 0..=WRITER_ROUNDS {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        if round < WRITER_ROUNDS {
            cx.read(|cx| app.read(cx).preferences_writer.drain());
        }
    }
    panic!("the preference writer answered, but not as expected");
}

pub(super) fn applied(cx: &mut VisualTestContext) -> Palette {
    cx.read(palette)
}

pub(super) fn drain_preference_writer(cx: &mut VisualTestContext, app: &Entity<TestApp>) {
    cx.read(|cx| app.read(cx).preferences_writer.drain());
    cx.run_until_parked();
}

pub(super) fn page_renders(cx: &mut VisualTestContext, app: &Entity<TestApp>) -> usize {
    cx.read(|cx| app.read(cx).page_renders)
}

pub(super) fn draw_count(cx: &mut VisualTestContext, app: &Entity<TestApp>) -> usize {
    cx.read(|cx| app.read(cx).draws.len())
}

pub(super) fn submissions(cx: &mut VisualTestContext, app: &Entity<TestApp>) -> (usize, bool) {
    cx.read(|cx| {
        let app = app.read(cx);
        (
            app.preferences_writer.pending_count(),
            app.theme_editor.save_pending(),
        )
    })
}

pub(super) fn mouse_away(cx: &mut VisualTestContext) {
    cx.simulate_mouse_move(point(px(-8.), px(-8.)), None, Modifiers::default());
    settle(cx);
}

pub(super) fn seed_themes(cx: &mut VisualTestContext, app: &Entity<TestApp>, count: u32) {
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            let themes = (1..=count)
                .map(|n| {
                    let base = ThemeChoice::ALL[(n as usize - 1) % ThemeChoice::ALL.len()];
                    CustomTheme::from_base(n, format!("Seed {n:02}"), base)
                })
                .collect();
            app.set_custom_themes(themes, cx);
            cx.notify();
        })
    });
    settle(cx);
}

pub(super) fn focused_row(
    app: &Entity<TestApp>,
    window: &mut Window,
    cx: &mut App,
) -> Option<(usize, usize)> {
    app.update(cx, |app, cx| {
        app.theme_editor
            .focused_row_action(&app.custom_themes, window, cx)
    })
}

pub(super) fn row_in_view(app: &Entity<TestApp>, row: usize, cx: &App) -> bool {
    let app = app.read(cx);
    let state = app.theme_editor.rows_scroll().0.borrow();
    let Some(size) = state.last_item_size else {
        return false;
    };
    let viewport = size.item.height;
    let height = size.contents.height / app.custom_themes.len() as f32;
    let top = height * row as f32 + state.base_handle.offset().y;
    top >= px(-0.5) && top + height <= viewport + px(0.5)
}

pub(super) fn entry_visible(scroll: &ScrollHandle, index: usize) -> bool {
    let container = scroll.bounds();
    let offset = scroll.offset();
    scroll.bounds_for_item(index).is_some_and(|item| {
        item.top() + offset.y >= container.top() - px(0.5)
            && item.bottom() + offset.y <= container.bottom() + px(0.5)
    })
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Under {
    Resize(f32, f32),
    TextSize(u8),
}

pub(super) fn set_text_size(cx: &mut VisualTestContext, app: &Entity<TestApp>, text_size: u8) {
    cx.update(|window, cx| {
        app.update(cx, |app, _| app.settings.interface_text_size = text_size);
        appearance::apply_text_sizes(text_size, 12, window, cx);
    });
}

pub(super) fn open_editor_at(
    cx: &mut VisualTestContext,
    app: &Entity<TestApp>,
    text_size: u8,
    width: f32,
    height: f32,
) -> Entity<ThemeForm> {
    set_text_size(cx, app, text_size);
    cx.simulate_resize(size(px(width), px(height)));
    settle(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_theme_editor(None, window, cx)));
    settle(cx);
    let form = form(cx, app);
    next_frame(cx);
    form
}

pub(super) fn drawn_popover_fills(window: &Window, cx: &App) -> Vec<Bounds<ScaledPixels>> {
    let surface = Background::from(gpui_kit::component::Theme::global(cx).popover);
    window
        .painted_quads()
        .into_iter()
        .filter(|quad| quad.background == surface)
        .map(|quad| quad.bounds)
        .collect()
}

pub(super) fn new_popover(
    window: &Window,
    cx: &App,
    before: &[Bounds<ScaledPixels>],
) -> Option<Bounds<Pixels>> {
    let scale = window.scale_factor();
    let logical = |value: ScaledPixels| px(value.as_f32() / scale);
    drawn_popover_fills(window, cx)
        .into_iter()
        .filter(|fill| !before.contains(fill))
        .map(|fill| {
            Bounds::from_corners(
                point(logical(fill.left()), logical(fill.top())),
                point(logical(fill.right()), logical(fill.bottom())),
            )
        })
        .max_by(|a, b| {
            f32::from(a.size.width * f32::from(a.size.height))
                .total_cmp(&f32::from(b.size.width * f32::from(b.size.height)))
        })
}

pub(super) fn frames_through(
    cx: &mut VisualTestContext,
    reveal: &FocusReveal,
    change: impl FnOnce(&mut VisualTestContext),
) -> Vec<gitturtle_ui::focus_reveal::tests::Painted> {
    reveal.take_painted();
    change(cx);
    cx.run_until_parked();
    reveal.take_painted()
}

pub(super) fn painted_whole(
    frame: &gitturtle_ui::focus_reveal::tests::Painted,
    room: Pixels,
) -> bool {
    frame.control.is_some_and(|control| {
        control.top() - room >= frame.viewport.top() - px(0.01)
            && control.bottom() + room <= frame.viewport.bottom() + px(0.01)
    })
}

pub(super) fn popover_order(
    trigger: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) -> Vec<FocusHandle> {
    let start = window.focused(cx).expect("a focused stop");
    let (mut all, mut stops) = (Vec::new(), Vec::new());
    loop {
        window.focus_next(cx);
        let reached = window.focused(cx).expect("a stop");
        if all.contains(&reached) {
            break;
        }
        all.push(reached.clone());
        if trigger.contains_focused(window, cx) && !trigger.is_focused(window) {
            stops.push(reached);
        }
    }
    window.focus(&start, cx);
    stops
}

pub(super) fn kit_ring_whole_in_popover(cx: &mut VisualTestContext) -> bool {
    let (outer, setting, surface) = cx.update(|window, cx| {
        let theme = gpui_kit::component::Theme::global(cx);
        let setting = theme.button_focus_ring;
        let colour = theme.ring.alpha(setting.opacity);
        let scale = window.scale_factor();
        let logical = |value: ScaledPixels| px(value.as_f32() / scale);
        let outer = window.painted_quads().into_iter().find_map(|quad| {
            (quad.border_color == colour
                && quad.border_widths.top.as_f32() == setting.width.as_f32() * scale)
                .then(|| {
                    Bounds::from_corners(
                        gpui::point(logical(quad.bounds.left()), logical(quad.bounds.top())),
                        gpui::point(logical(quad.bounds.right()), logical(quad.bounds.bottom())),
                    )
                })
        });
        (outer, setting, Background::from(theme.popover))
    });
    let Some(outer) = outer else {
        return false;
    };
    let footprint = setting.gap + setting.width;
    let quads = painted_quads(cx);
    let ring = PaintedRing::around(&quads, outer.dilate(-footprint), footprint);
    ring.edges(setting.width)
        .into_iter()
        .all(|(_, band)| ring.shows(band))
        && quads.iter().any(|quad| {
            quad.background == surface
                && quad.bounds.left() <= outer.left()
                && quad.bounds.top() <= outer.top()
                && outer.right() <= quad.bounds.right()
                && outer.bottom() <= quad.bounds.bottom()
        })
}

pub(super) fn whole_trigger_ring(cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    let accent = Hsla::from(rgb(applied(cx).accent));
    let outer = cx.update(|window, _| {
        let scale = window.scale_factor();
        let logical = |value: ScaledPixels| px(value.as_f32() / scale);
        window.painted_quads().into_iter().find_map(|quad| {
            (quad.border_color == accent && quad.border_widths.top.as_f32() == 2. * scale).then(
                || {
                    Bounds::from_corners(
                        gpui::point(logical(quad.bounds.left()), logical(quad.bounds.top())),
                        gpui::point(logical(quad.bounds.right()), logical(quad.bounds.bottom())),
                    )
                },
            )
        })
    });
    let outer = outer?;
    let ring = PaintedRing::around(&painted_quads(cx), outer, Pixels::ZERO);
    ring.edges(px(2.))
        .into_iter()
        .all(|(_, band)| ring.shows(band))
        .then_some(outer)
}

pub(super) fn first_picker(
    cx: &mut VisualTestContext,
    app: &Entity<TestApp>,
) -> (
    Entity<ThemeForm>,
    Entity<ColorPickerState>,
    FocusHandle,
    FocusHandle,
) {
    cx.simulate_resize(size(px(1480.), px(973.)));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    settle(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_theme_editor(None, window, cx)));
    settle(cx);
    let form = form(cx, app);
    let picker = cx.read(|cx| form.read(cx).row(TokenKind::ALL[0]).picker.clone());
    let trigger = cx.read(|cx| picker.focus_handle(cx));
    let hex = cx.read(|cx| picker.read(cx).hex_input().read(cx).focus_handle(cx));
    cx.update(|window, cx| trigger.focus(window, cx));
    settle(cx);
    (form, picker, trigger, hex)
}

pub(super) fn focused_stop(cx: &mut VisualTestContext) -> FocusHandle {
    cx.update(|window, cx| window.focused(cx).expect("a stop holds focus"))
}

pub(super) fn in_popover(cx: &mut VisualTestContext, trigger: &FocusHandle) -> bool {
    cx.update(|window, cx| trigger.contains_focused(window, cx) && !trigger.is_focused(window))
}

#[derive(Debug)]
pub(super) struct PaintedQuad {
    pub(super) order: u32,
    pub(super) bounds: Bounds<Pixels>,
    pub(super) mask: Bounds<Pixels>,
    pub(super) background: Background,
    pub(super) border: Pixels,
    pub(super) radius: Pixels,
}

pub(super) fn painted_quads(cx: &mut VisualTestContext) -> Vec<PaintedQuad> {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let logical = |value: ScaledPixels| px(value.as_f32() / scale);
        let bounds = |bounds: Bounds<ScaledPixels>| {
            Bounds::from_corners(
                gpui::point(logical(bounds.left()), logical(bounds.top())),
                gpui::point(logical(bounds.right()), logical(bounds.bottom())),
            )
        };
        window
            .painted_quads()
            .into_iter()
            .map(|quad| PaintedQuad {
                order: quad.order,
                bounds: bounds(quad.bounds),
                mask: bounds(quad.content_mask.bounds),
                background: quad.background,
                border: logical(quad.border_widths.bottom),
                radius: logical(quad.corner_radii.top_left),
            })
            .collect()
    })
}

pub(super) fn installed_ring(
    cx: &mut VisualTestContext,
) -> (gpui_kit::component::FocusRing, Pixels) {
    let ring = cx.read(|cx| gpui_kit::component::Theme::global(cx).button_focus_ring);
    assert_eq!(ring, appearance::BUTTON_FOCUS_RING, "the palette's ring");
    (ring, ring.gap + ring.width)
}

pub(super) struct PaintedRing {
    pub(super) outer: Bounds<Pixels>,
    pub(super) parts: Vec<(u32, Bounds<Pixels>)>,
}

impl PaintedRing {
    pub(super) fn around(quads: &[PaintedQuad], button: Bounds<Pixels>, footprint: Pixels) -> Self {
        let outer = button.dilate(footprint);
        let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.01);
        let parts = quads
            .iter()
            .filter(|quad| {
                quad.background.is_transparent()
                    && quad.border > Pixels::ZERO
                    && near(quad.bounds.left(), outer.left())
                    && near(quad.bounds.top(), outer.top())
                    && near(quad.bounds.right(), outer.right())
                    && near(quad.bounds.bottom(), outer.bottom())
            })
            .map(|quad| (quad.order, quad.bounds.intersect(&quad.mask)))
            .collect::<Vec<_>>();
        assert!(!parts.is_empty(), "a ring painted at {outer:?}");
        Self { outer, parts }
    }

    pub(super) fn edges(&self, width: Pixels) -> [(&'static str, Bounds<Pixels>); 4] {
        let outer = self.outer;
        [
            (
                "top",
                Bounds::from_corners(
                    outer.origin,
                    gpui::point(outer.right(), outer.top() + width),
                ),
            ),
            (
                "bottom",
                Bounds::from_corners(
                    gpui::point(outer.left(), outer.bottom() - width),
                    outer.bottom_right(),
                ),
            ),
            (
                "left",
                Bounds::from_corners(
                    outer.origin,
                    gpui::point(outer.left() + width, outer.bottom()),
                ),
            ),
            (
                "right",
                Bounds::from_corners(
                    gpui::point(outer.right() - width, outer.top()),
                    outer.bottom_right(),
                ),
            ),
        ]
    }

    pub(super) fn shows(&self, band: Bounds<Pixels>) -> bool {
        let step = 0.25;
        let columns = (f32::from(band.size.width) / step).ceil() as usize;
        let rows = (f32::from(band.size.height) / step).ceil() as usize;
        (0..columns).all(|column| {
            (0..rows).all(|row| {
                let sample = gpui::point(
                    band.left() + px((column as f32 + 0.5) * step),
                    band.top() + px((row as f32 + 0.5) * step),
                );
                self.parts.iter().any(|(_, part)| part.contains(&sample))
            })
        })
    }

    pub(super) fn order(&self, band: Bounds<Pixels>) -> u32 {
        self.parts
            .iter()
            .filter(|(_, part)| part.intersects(&band))
            .map(|(order, _)| *order)
            .min()
            .expect("a part paints the band")
    }
}

pub(super) fn holds(outer: Bounds<Pixels>, inner: Bounds<Pixels>) -> bool {
    let slack = px(0.01);
    outer.left() <= inner.left() + slack
        && outer.top() <= inner.top() + slack
        && outer.right() + slack >= inner.right()
        && outer.bottom() + slack >= inner.bottom()
}

pub(super) fn button_ringed(cx: &mut VisualTestContext, control: Bounds<Pixels>) -> bool {
    cx.update(|window, cx| rings_drawn(window, cx)(control))
}

pub(super) fn rings_drawn(window: &Window, cx: &App) -> impl Fn(Bounds<Pixels>) -> bool + use<> {
    let scale = window.scale_factor();
    let setting = gpui_kit::component::Theme::global(cx).button_focus_ring;
    let quads = window.painted_quads();
    move |control| {
        let footprint = control.dilate(setting.gap + setting.width);
        quads.iter().any(|quad| {
            let b = quad.bounds;
            let near =
                |edge: f32, expected: Pixels| (px(edge / scale) - expected).abs() <= px(1. / scale);
            near(b.left().as_f32(), footprint.left())
                && near(b.top().as_f32(), footprint.top())
                && near(b.right().as_f32(), footprint.right())
                && near(b.bottom().as_f32(), footprint.bottom())
                && quad.border_widths.top.as_f32() == setting.width.as_f32() * scale
        })
    }
}

pub(super) fn panel_bounds(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    let form = bounds(cx, "theme-editor".into());
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let logical = |value: ScaledPixels| px(value.as_f32() / scale);
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                let widths = quad.border_widths;
                [widths.top, widths.right, widths.bottom, widths.left]
                    .iter()
                    .all(|width| logical(*width) == px(1.))
            })
            .map(|quad| {
                Bounds::from_corners(
                    point(logical(quad.bounds.left()), logical(quad.bounds.top())),
                    point(logical(quad.bounds.right()), logical(quad.bounds.bottom())),
                )
            })
            .filter(|panel| {
                panel.left() < form.left()
                    && panel.top() < form.top()
                    && panel.right() > form.right()
                    && panel.bottom() > form.bottom()
            })
            .min_by(|a, b| {
                f32::from(a.size.width * f32::from(a.size.height))
                    .total_cmp(&f32::from(b.size.width * f32::from(b.size.height)))
            })
            .expect("the alert paints a bordered panel around the form")
    })
}

pub(super) fn status_bar_top(cx: &mut VisualTestContext) -> Pixels {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let drawable = window.viewport_size().to_device_pixels(scale);
        let (right, foot) = (
            ScaledPixels::from(drawable.width),
            ScaledPixels::from(drawable.height),
        );
        let none = ScaledPixels(0.);
        let mut bars: Vec<_> = window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                let widths = quad.border_widths;
                widths.top > none
                    && [widths.right, widths.bottom, widths.left]
                        .iter()
                        .all(|width| *width == none)
                    && quad.bounds.left() == none
                    && quad.bounds.right() == right
                    && quad.bounds.bottom() == foot
            })
            .map(|quad| quad.bounds.top())
            .collect();
        bars.dedup();
        let [top] = bars[..] else {
            panic!(
                "one status bar ending on the drawable's last column and row, \
                 {drawable:?} at {scale}: {bars:?}"
            )
        };
        let tall = window.pixel_snap(appearance::ui_size(STATUS_BAR_HEIGHT));
        assert_eq!(
            foot - top,
            ScaledPixels((f32::from(tall) * scale).round()),
            "the status bar is STATUS_BAR_HEIGHT tall at the text size, {tall:?} at {scale}"
        );
        px(top.as_f32() / scale)
    })
}

pub(super) fn body_clip(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    let save = bounds(cx, "theme-editor-save".into());
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.01);
    painted_quads(cx)
        .into_iter()
        .find(|quad| {
            !quad.background.is_transparent()
                && near(quad.bounds.left(), save.left())
                && near(quad.bounds.top(), save.top())
                && near(quad.bounds.right(), save.right())
                && near(quad.bounds.bottom(), save.bottom())
        })
        .map(|quad| quad.mask)
        .expect("Save paints its fill")
}

#[cfg(unix)]
pub(super) struct ReadOnlyPreferences(PathBuf);

#[cfg(unix)]
impl ReadOnlyPreferences {
    pub(super) fn new() -> Self {
        use std::os::unix::fs::PermissionsExt;
        let directory = preferences::test_settings_directory().path().to_owned();
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o500))
            .expect("make the preference directory read-only");
        Self(directory)
    }
}

#[cfg(unix)]
impl Drop for ReadOnlyPreferences {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
    }
}

#[cfg(unix)]
pub(super) fn refuse_a_save(
    cx: &mut VisualTestContext,
    app: &Entity<TestApp>,
    form: &Entity<ThemeForm>,
) {
    let refused = ReadOnlyPreferences::new();
    click(cx, "theme-editor-save");
    wait_for(cx, app, |cx| {
        cx.read(|cx| {
            let form = form.read(cx);
            !form.pending && form.error.is_some()
        })
    });
    drop(refused);
    let error = cx.read(|cx| form.read(cx).error.clone()).unwrap();
    assert!(
        error.starts_with("Could not save the theme: Save preferences: "),
        "{error}"
    );
    settle(cx);
}

pub(super) fn with_active_harbor(cx: &mut VisualTestContext, app: &Entity<TestApp>) -> CustomTheme {
    let theme = CustomTheme::from_base(7, "Harbor", ThemeChoice::Nord);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_custom_themes(vec![theme.clone()], cx);
            app.settings.theme = ThemeSelection::Custom(7);
            app.apply_appearance(window, cx);
        })
    });
    settle(cx);
    theme
}

pub(super) fn open_delete_alert(cx: &mut VisualTestContext, app: &Entity<TestApp>) {
    let card = cx.update(|_, cx| app.read(cx).theme_editor.card_focus(cx));
    cx.update(|window, cx| {
        card.focus(window, cx);
        window.focus_next(cx);
    });
    cx.simulate_keystrokes("tab tab tab tab");
    settle(cx);
    assert!(
        cx.update(|window, cx| card.contains_focused(window, cx)),
        "Delete… is the fifth tab stop in the card"
    );
    assert!(key_frame(cx, "space", |window, cx| window.has_active_dialog(cx)));
    native_frame(cx);
    assert!(cx.debug_bounds("delete-theme-cancel").is_some());
    assert!(cx.debug_bounds("delete-theme-confirm").is_some());
}

pub(super) fn transfer_result(
    cx: &mut VisualTestContext,
    app: &Entity<TestApp>,
) -> (Option<String>, Option<String>, bool) {
    cx.read(|cx| {
        let state = &app.read(cx).theme_editor;
        (
            state.notice.clone(),
            state.error.clone(),
            state.transfer_pending,
        )
    })
}

pub(super) fn hold_preference_executor(
    cx: &mut VisualTestContext,
    app: &Entity<TestApp>,
) -> std::sync::mpsc::Sender<()> {
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let (started, _reached) = std::sync::mpsc::channel::<()>();
    let _reply = cx.read(|cx| {
        app.read(cx).preferences_writer.submit(move || {
            let _ = started.send(());
            let _ = wait.recv();
            Ok(())
        })
    });
    settle(cx);
    release
}

pub(super) fn assert_waits_for_the_executor(
    cx: &mut VisualTestContext,
    app: &Entity<TestApp>,
    hold: std::sync::mpsc::Sender<()>,
) {
    for _ in 0..3 {
        settle(cx);
    }
    let (notice, error, pending) = transfer_result(cx, app);
    assert_eq!(
        (notice, error),
        (None, None),
        "the file work waits for the preference executor"
    );
    assert!(pending, "the card keeps the transfer until it reports");
    drop(hold);
}

pub(super) fn export_to(
    cx: &mut VisualTestContext,
    app: &Entity<TestApp>,
    id: u32,
    destination: Option<PathBuf>,
    hold: Option<std::sync::mpsc::Sender<()>>,
) -> (Option<String>, Option<String>) {
    click(cx, format!("export-custom-theme-{id}").leak());
    cx.simulate_new_path_selection(|_| destination);
    if let Some(hold) = hold {
        assert_waits_for_the_executor(cx, app, hold);
    }
    finish_transfer(cx, app);
    let (notice, error, pending) = transfer_result(cx, app);
    assert!(!pending, "the export released the card");
    (notice, error)
}

pub(super) fn import_file(
    cx: &mut VisualTestContext,
    app: &Entity<TestApp>,
    chosen: Option<PathBuf>,
    hold: Option<std::sync::mpsc::Sender<()>>,
) -> (Option<String>, Option<String>) {
    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.import_custom_theme(window, cx));
    });
    settle(cx);
    cx.simulate_path_prompt_response(|options| {
        assert!(
            options.files && !options.directories && !options.multiple,
            "the theme picker chooses one existing file"
        );
        chosen.map(|path| vec![path])
    });
    if let Some(hold) = hold {
        assert_waits_for_the_executor(cx, app, hold);
    }
    finish_transfer(cx, app);
    let (notice, error, _) = transfer_result(cx, app);
    assert!(
        !cx.read(|cx| app.read(cx).theme_transfer_busy()),
        "the import and its save released the card"
    );
    (notice, error)
}

pub(super) fn input_node<S: Render>(
    cx: &mut VisualTestContext,
    field: &Entity<S>,
) -> accesskit::Node {
    use gpui::Element as _;
    let mut written = None;
    let viewport = cx.update(|window, _| window.viewport_size());
    cx.draw(point(px(0.), px(0.)), viewport, |window, cx| {
        field.update(cx, |state, cx| {
            let element = Render::render(state, window, cx).into_element();
            let mut node = accesskit::Node::new(element.a11y_role().unwrap());
            element.write_a11y_info(&mut node);
            written = Some(node);
        });
        div()
    });
    written.expect("the field's element was built")
}

pub(super) fn find_menu_surface(
    cx: &mut VisualTestContext,
    item: Bounds<Pixels>,
) -> Option<(u32, Bounds<Pixels>)> {
    cx.update(|window, cx| {
        let fill = Background::from(gpui_kit::component::Theme::global(cx).popover);
        let scale = window.scale_factor();
        let logical = |value: gpui_kit::ScaledPixels| px(value.as_f32() / scale);
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background == fill)
            .map(|quad| {
                let bounds = Bounds::from_corners(
                    point(logical(quad.bounds.left()), logical(quad.bounds.top())),
                    point(logical(quad.bounds.right()), logical(quad.bounds.bottom())),
                );
                (quad.order, bounds)
            })
            .filter(|(_, surface)| surface.contains(&item.center()))
            .max_by_key(|(order, _)| *order)
    })
}

pub(super) fn menu_rows(
    cx: &mut VisualTestContext,
    labels: &[&str],
) -> Vec<(String, Bounds<Pixels>)> {
    const ROLES: [&str; 7] = [
        "MenuItem",
        "MenuItem disabled",
        "MenuItemCheckBox True",
        "MenuItemCheckBox False",
        "MenuItemCheckBox True disabled",
        "MenuItemCheckBox False disabled",
        "Label",
    ];
    labels
        .iter()
        .filter_map(|label| {
            ROLES
                .iter()
                .find_map(|role| {
                    let selector = format!("menu-item: {label} · {role}");
                    cx.debug_bounds(Box::leak(selector.into_boxed_str()))
                })
                .map(|row| (label.to_string(), row))
        })
        .collect()
}

pub(super) fn assert_menu_keeps_its_rows(
    cx: &mut VisualTestContext,
    at: &str,
    rows: &[(String, Bounds<Pixels>)],
    uncapped: &[(String, Bounds<Pixels>)],
) -> (Bounds<Pixels>, bool) {
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.01);
    let surface = rows
        .iter()
        .filter_map(|(_, row)| find_menu_surface(cx, *row))
        .max_by_key(|(order, _)| *order)
        .map(|(_, surface)| surface)
        .expect("the menu's surface");
    let scrolled_from_top = rows[0].1.top() < surface.top() - px(0.01);
    let status = status_bar_top(cx);
    assert!(
        surface.bottom() <= status - px(8.) + px(0.25),
        "{at}: the menu {surface:?} ends 8 px above the status bar at {status:?}"
    );
    let reference = |label: &str| uncapped.iter().position(|(name, _)| name == label);
    for (label, row) in rows {
        if let Some(ix) = reference(label) {
            let fits = uncapped[ix].1;
            assert!(
                near(row.size.height, fits.size.height),
                "{at}: {label:?} is {row:?}, {fits:?} where the menu fits"
            );
        }
        if !scrolled_from_top {
            assert!(
                row.bottom() <= surface.bottom() + px(0.01)
                    || row.top() >= surface.bottom() - px(0.01),
                "{at}: the menu {surface:?} cuts {label:?} at {row:?}"
            );
        }
    }
    for pair in rows.windows(2) {
        let ((above, first), (below, second)) = (&pair[0], &pair[1]);
        if let (Some(i), Some(j)) = (reference(above), reference(below))
            && j == i + 1
        {
            let fits = uncapped[j].1.top() - uncapped[i].1.top();
            assert!(
                near(second.top() - first.top(), fits),
                "{at}: {below:?} at {second:?} lies {:?} below {above:?} at {first:?}, \
                 {fits:?} where the menu fits",
                second.top() - first.top()
            );
        }
    }
    let folded = scrolled_from_top
        || rows
            .iter()
            .any(|(_, row)| row.top() >= surface.bottom() - px(0.01));
    let scrollbar = cx.debug_bounds("popup-menu-scrollbar");
    if !folded {
        assert!(
            scrollbar.is_none(),
            "{at}: a menu whose rows fit draws no scrollbar"
        );
        return (surface, folded);
    }
    assert!(scrollbar.is_some(), "{at}: the menu has its scrollbar");
    let width = gpui_kit::base::Scrollbar::width();
    let track = surface.right() - width;
    let bar: Vec<Bounds<Pixels>> = cx.update(|window, cx| {
        let fill = Background::from(gpui_kit::component::Theme::global(cx).popover);
        let scale = window.scale_factor();
        let logical = |value: gpui_kit::ScaledPixels| px(value.as_f32() / scale);
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background != fill && !quad.background.is_transparent())
            .map(|quad| {
                Bounds::from_corners(
                    point(logical(quad.bounds.left()), logical(quad.bounds.top())),
                    point(logical(quad.bounds.right()), logical(quad.bounds.bottom())),
                )
            })
            .filter(|quad| {
                quad.left() >= track - px(0.01)
                    && quad.right() <= surface.right() + px(0.01)
                    && quad.top() >= surface.top() - px(0.01)
                    && quad.bottom() <= surface.bottom() + px(0.01)
            })
            .collect()
    });
    assert!(
        bar.iter().any(|quad| quad.size.width < width - px(0.01)),
        "{at}: the menu shows its scrollbar's thumb while rows lie past its fold: {bar:?}"
    );
    for quad in &bar {
        for (label, row) in rows {
            assert!(
                row.right() <= quad.left() + px(0.01),
                "{at}: the scrollbar's {quad:?} covers {label:?} at {row:?}"
            );
        }
    }
    (surface, folded)
}

pub(crate) struct Reachable {
    pub(crate) label: Option<String>,
}

pub(crate) fn reachable(update: accesskit::TreeUpdate) -> Vec<Reachable> {
    use accesskit_consumer::{Node, Tree, common_filter};
    fn walk(node: Node<'_>, found: &mut Vec<Reachable>) {
        found.push(Reachable {
            label: node.label(),
        });
        for child in node.filtered_children(common_filter) {
            walk(child, found);
        }
    }
    let tree = Tree::new(update, true);
    let mut found = Vec::new();
    walk(tree.state().root(), &mut found);
    found
}
