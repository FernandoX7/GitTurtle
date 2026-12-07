//! Native conventions and explicitly initiated local application handoff.
use crate::*;
use focus_reveal::{FocusReveal, Trigger};
use gpui_kit::component::{
    WindowExt,
    input::{Copy, Cut, Paste, Redo, SelectAll, Undo},
};
use std::path::Path;

gpui_kit::actions!(
    gitturtle_platform,
    [
        ShowHistory,
        RevealRepository,
        OpenEditor,
        OpenTerminal,
        ShortcutHelp,
        MainMenu,
        BrowseStashes,
        MinimizeWindow,
        CloseWindow,
        ZoomWindow,
        HideApplication,
        HideOtherApplications,
        ShowAllApplications
    ]
);

#[cfg(target_os = "linux")]
pub(super) struct PrimaryMenu {
    owner: WeakEntity<GitTurtle>,
    menu: Option<Entity<gpui_kit::component::menu::PopupMenu>>,
    return_focus: Option<FocusHandle>,
    _dismiss: Option<Subscription>,
    _focus_out: Option<Subscription>,
    /// Builds the open menu's rows again in place as what they read
    /// changes (`toggle`).
    _follows: Option<Subscription>,
    /// Whether the trigger shows "Menu" beside its icon, as the tab strip
    /// decides each frame (`GitTurtle::tab_strip_labels`) before this view
    /// renders inside it.
    labelled: bool,
    /// The trigger's bounds as the last frame painted them, below which the
    /// menu opens.
    trigger: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
}

/// One of the Main Menu's rows as it is built ([`PrimaryMenu::rows`]): its
/// command, the palette's reason it is refused, and the write it waits
/// for, which it states; `None` for a separator.
#[cfg(target_os = "linux")]
type MainMenuRow = Option<(
    command_palette::CommandSpec,
    Option<&'static str>,
    Option<native_accessibility::MenuWait>,
)>;

/// What a Main Menu row draws ([`PrimaryMenu::drawn`]): its command, the
/// reason it is refused and the write it waits for; `None` for a
/// separator. The open menu is built again when these change.
#[cfg(target_os = "linux")]
type DrawnRow = Option<(
    command_palette::CommandId,
    Option<&'static str>,
    Option<native_accessibility::MenuWait>,
)>;

#[cfg(target_os = "linux")]
impl PrimaryMenu {
    /// The Main Menu's commands in order, `None` for a separator. Browse
    /// stashes… follows the View menu's repository inspectors, as the
    /// palette lists it among the repository's tools.
    const ORDER: [Option<command_palette::CommandId>; 20] = {
        use command_palette::CommandId;
        [
            Some(CommandId::Open),
            Some(CommandId::Projects),
            None,
            Some(CommandId::History),
            Some(CommandId::Changes),
            Some(CommandId::QuickOpen),
            Some(CommandId::Compare),
            Some(CommandId::Stashes),
            None,
            Some(CommandId::Editor),
            Some(CommandId::Terminal),
            Some(CommandId::Reveal),
            None,
            Some(CommandId::Palette),
            Some(CommandId::Activity),
            None,
            Some(CommandId::Settings),
            Some(CommandId::Help),
            Some(CommandId::About),
            Some(CommandId::CheckForUpdates),
        ]
    };

    pub(super) fn new(owner: WeakEntity<GitTurtle>) -> Self {
        Self {
            owner,
            menu: None,
            return_focus: None,
            _dismiss: None,
            _focus_out: None,
            _follows: None,
            labelled: true,
            trigger: Default::default(),
        }
    }

    /// Shows the trigger's label, or only its icon where the tab strip
    /// gives its room to the tabs' names. The strip sets it while it
    /// renders, before this view renders inside it in the same frame, so it
    /// needs no notification.
    pub(super) fn set_labelled(&mut self, labelled: bool) {
        self.labelled = labelled;
    }

    /// The Main Menu's rows as `app` reads them now: each command's reason
    /// is the palette's, and Browse stashes… waits for a write as the
    /// Working Changes Actions menu's item does, and says so.
    fn rows(app: &GitTurtle, window: &Window, cx: &App) -> Vec<MainMenuRow> {
        use command_palette::{COMMANDS, CommandId};
        #[cfg(test)]
        main_menu_tests::ROWS_READ.with(|read| read.set(read.get() + 1));
        Self::ORDER
            .iter()
            .map(|id| {
                id.map(|id| {
                    let spec = *COMMANDS
                        .iter()
                        .find(|spec| spec.id == id)
                        .expect("menu command is registered");
                    let reason = app.menu_command_reason(id, window, cx);
                    let wait = if id == CommandId::Stashes {
                        app.stashes_menu_wait(reason)
                    } else {
                        None
                    };
                    (spec, reason, wait)
                })
            })
            .collect()
    }

    /// What `rows` draw: each row's command, reason and wait.
    fn drawn(rows: &[MainMenuRow]) -> Vec<DrawnRow> {
        rows.iter()
            .map(|row| row.map(|(spec, reason, wait)| (spec.id, reason, wait)))
            .collect()
    }

    pub(super) fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_some() {
            self.close(window, cx);
            return;
        }
        if window.has_active_dialog(cx) || window.has_active_sheet(cx) {
            return;
        }
        use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let path = owner.read(cx).path.clone();
        let focus = native_accessibility::pointer_menu_return(window, cx)
            .flatten()
            .or_else(|| window.focused(cx))
            .unwrap_or_else(|| owner.read(cx).app_focus.clone());
        native_accessibility::close_tab_menus(window, cx);
        self.return_focus = Some(focus.clone());
        let rows = Self::rows(owner.read(cx), window, cx);
        let target = self.owner.clone();
        // The menu's fill opens the kit's popup offset below its trigger
        // (the popup's top padding), the gap every menu keeps between its
        // drawn edge and what it opened from (`appearance::popup_gap`), and
        // from F10, Enter or Space with its first command under the
        // keyboard's cursor (`native_accessibility::open_menu`).
        let top = self
            .trigger
            .get()
            .map(|trigger| trigger.bottom() + gpui_kit::component::popup_offset(window, cx));
        let keyboard = window.last_input_was_keyboard();
        // The menu with `rows`, as it opens and as it is built again. Each
        // item acts on the repository the menu opened for, checked again
        // as it is chosen (`run_menu_command`).
        let build = std::rc::Rc::new(
            move |mut menu: PopupMenu,
                  rows: &[MainMenuRow],
                  window: &mut Window,
                  cx: &mut Context<PopupMenu>| {
                menu = menu
                    .action_context(focus.clone())
                    .min_w(appearance::ui_size(305.))
                    .max_w((window.viewport_size().width - px(24.)).min(appearance::ui_size(390.)));
                for row in rows {
                    let Some((spec, reason, wait)) = row else {
                        menu = menu.separator();
                        continue;
                    };
                    let command = spec.id;
                    let target = target.clone();
                    let path = path.clone();
                    let return_focus = focus.clone();
                    let mut item = match wait {
                        Some(wait) => {
                            native_accessibility::waiting_item(spec.label, false, Some(*wait))
                        }
                        None => PopupMenuItem::new(spec.label).disabled(reason.is_some()),
                    };
                    if let Some(action) = spec.shortcut.and_then(shortcuts::action) {
                        item = item.action(action);
                    }
                    menu = menu.item(item.on_click(move |_, window, cx| {
                        // Restore the originating editor before opening the
                        // workflow; modal return focus must never capture
                        // this transient menu.
                        return_focus.focus(window, cx);
                        let _ = target.update(cx, |this, cx| {
                            this.run_menu_command(command, &path, window, cx)
                        });
                    }));
                }
                native_accessibility::open_menu(menu, keyboard, top, None, window, cx)
            },
        );
        let menu = PopupMenu::build(window, cx, {
            let (build, rows) = (build.clone(), rows.clone());
            move |menu, window, cx| {
                // Opened for the tab shown, it closes as another tab shows
                // or that tab closes, as every menu does, focus left where
                // the change puts it: left open as a new tab opened, its
                // items did nothing, each checked against the repository it
                // opened for (`run_menu_command`).
                native_accessibility::closes_as_its_tab_changes(window, cx);
                build(menu, &rows, window, cx)
            }
        });
        // A write that starts or ends while the menu is open, or the reload
        // after it landing, builds its rows again in place, as the Actions
        // menu follows writes (`AppDropdown::follows_writes`), the kit
        // keeping the keyboard's cursor on its item or resting it while that
        // item waits: built only as it opened, Browse stashes… went on
        // saying "Fetching…" once the fetch had ended, and an item the write
        // refused stayed refused until the menu was opened again.
        // Every notify of the app reaches it, as a fetch's progress notices
        // do, so it compares what the rows read (`MenuState`), a few fields,
        // and reads the rows only as that changes: each row's reason reads
        // the palette's availability, which clones the selection's scope,
        // so reading them allocated for each of the menu's fifteen commands
        // at every notify.
        let mut read = owner.read(cx).menu_state(cx);
        let mut drawn = Self::drawn(&rows);
        self._follows = Some(
            cx.observe_in(&owner, window, move |this, owner, window, cx| {
                let Some(menu) = this.menu.clone() else {
                    return;
                };
                let now = owner.read(cx).menu_state(cx);
                if now == read {
                    return;
                }
                read = now;
                let rows = Self::rows(owner.read(cx), window, cx);
                let now = Self::drawn(&rows);
                if now == drawn {
                    return;
                }
                drawn = now;
                let build = build.clone();
                menu.update(cx, |menu, cx| {
                    menu.rebuild(window, cx, move |menu, window, cx| {
                        build(menu, &rows, window, cx)
                    })
                });
            }),
        );
        // A rest that begins, the keyboard's cursor on Browse stashes… as a
        // write starts, says once why it waits, as every menu that follows
        // writes says it.
        native_accessibility::announces_resting(&menu, window, cx);
        self._dismiss = Some(
            cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, _, cx| {
                this.menu = None;
                this._follows = None;
                cx.notify();
            }),
        );
        let menu_focus = menu.focus_handle(cx);
        self._focus_out = Some(cx.on_focus_out(&menu_focus, window, |this, _, _, cx| {
            // A newly focused control or dialog owns focus now; remove the
            // transient menu without restoring over that destination.
            this.menu = None;
            this._follows = None;
            cx.notify();
        }));
        menu_focus.focus(window, cx);
        self.menu = Some(menu);
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._follows = None;
        if let Some(menu) = self.menu.take()
            && menu.focus_handle(cx).contains_focused(window, cx)
            && let Some(focus) = &self.return_focus
        {
            focus.focus(window, cx);
        }
        cx.notify();
    }
}

#[cfg(target_os = "linux")]
impl Render for PrimaryMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::{
            base::{ElementExt as _, Popup},
            component::IconName,
            prelude::FluentBuilder,
        };
        // Popup owns anchoring only. Keeping focus and opening in this entity
        // avoids a popover shell taking focus before we capture the editor.
        let open = self.menu.is_some();
        // Where the tab strip needs the room for its tabs' names, the
        // trigger is its icon alone, its name and tooltip unchanged.
        const NAME: &str = "Main Menu";
        let trigger = if self.labelled {
            button("main-menu", "Menu", "", open).accessibility_label(NAME)
        } else {
            crate::views::compact_control_name(button("main-menu", "", "", open), "main-menu", NAME)
        };
        // Its drawn edge, the ring outside its fill, stands the popup margin
        // inside the window, as every menu's does
        // (`gpui_kit::component::POPUP_WINDOW_MARGIN`): moved in from the
        // window's side at 13 pt, its fill stood 8 px in and its edge 7 px.
        let mut popup = Popup::new(
            "gitturtle-primary-menu",
            trigger
                .debug_selector(|| "main-menu".into())
                .icon(Icon::new(IconName::Menu).size(appearance::ui_size(16.)))
                .tooltip(format!(
                    "Main Menu · {}",
                    shortcuts::label(shortcuts::ShortcutId::MainMenu)
                ))
                .on_click(cx.listener(|this, _, window, cx| this.toggle(window, cx)))
                .on_prepaint({
                    let trigger = self.trigger.clone();
                    move |bounds, _, _| trigger.set(Some(bounds))
                }),
        )
        .margin(gpui_kit::component::popup_fill_margin())
        .when_some(self.menu.clone(), |popup, menu| {
            popup.content(
                div()
                    .pt(gpui_kit::component::popup_offset(window, cx))
                    .child(menu),
            )
        });
        // App shortcuts still work from an open menu. Close it before the
        // existing handler captures focus for its next workflow/dialog.
        for spec in shortcuts::SHORTCUTS {
            if spec.id == shortcuts::ShortcutId::MainMenu {
                continue;
            }
            let Some(action) = shortcuts::action(spec.id) else {
                continue;
            };
            let view = cx.entity();
            popup = popup.on_boxed_action(action.as_ref(), move |_, window, cx| {
                view.update(cx, |this, cx| this.close(window, cx));
                cx.propagate();
            });
        }
        popup
    }
}

/// What the native menus read from their window, compared with what they
/// were last built from in each frame it draws
/// ([`GitTurtle::update_native_menus`]), so they are built again only as it
/// changes: whether a repository is open, the write or request that runs
/// as the busy spell, by the label it runs under, whether Projects is
/// refused (`GitTurtle::projects_refusal`), which a wait for a dropped
/// review's read never refuses, since Projects ends it, whether the
/// repository's page is shown, whether a write runs or the reload after
/// it has yet to land (`GitTurtle::write_unsettled`), and whether the shown
/// tab is marked (`GitTurtle::shown_tab_unavailable`), which refuses Browse
/// Stashes… as the palette refuses it: without it, a mark that landed or
/// cleared built no menu, and View ▸ Browse Stashes… stayed as it was.
/// Each is a read of a field or two; Browse Stashes… is offered or refused
/// for the palette's reason, which reads exactly these, and waits for the
/// write they name ([`StashesItem`]). The Linux Main Menu, open, reads its
/// rows again only as these change (`PrimaryMenu::toggle`): the palette's
/// reason for each of its commands reads nothing else
/// (`CommandId::reason`), and the label the write runs under decides its
/// busy reason. A command added to that menu whose reason reads more, as
/// File History reads the selection, needs that read here too, or the open
/// menu would not follow it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MenuState {
    has_window: bool,
    repository: bool,
    busy: Option<&'static str>,
    other_window_busy: bool,
    projects_refused: bool,
    workspace: bool,
    unsettled: bool,
    unavailable: bool,
    has_tab: bool,
    fullscreen: bool,
    recent_signature: u64,
    pub(super) can_check_for_updates: bool,
    pub(super) update_ready_on_quit: bool,
}

impl Default for MenuState {
    fn default() -> Self {
        Self {
            has_window: false,
            repository: false,
            busy: None,
            other_window_busy: false,
            projects_refused: false,
            workspace: false,
            unsettled: false,
            unavailable: false,
            has_tab: false,
            fullscreen: false,
            recent_signature: 0,
            can_check_for_updates: true,
            update_ready_on_quit: false,
        }
    }
}

/// Browse Stashes… in the menu bar's View menu as the menus are built, as
/// the Linux Main Menu's Browse stashes… stands: offered, refused for a
/// reason of its own (no repository, or another page shown), or waiting
/// for a write, or the reload after it, by the label it runs under
/// ("Fetching…", "Refreshing…"), which its title then states after the
/// command, "Browse Stashes… · Fetching…", as a control waiting in place
/// says what it waits for (decided 2026-11-02: a native menu item has no
/// room of its own at its trailing edge for the write, which the Linux row
/// draws there, and its title is what VoiceOver reads).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StashesItem {
    Offered,
    Refused,
    Waits(&'static str),
}

impl StashesItem {
    /// The View menu's title for Browse Stashes… in this state.
    pub(super) fn title(self) -> std::borrow::Cow<'static, str> {
        const TITLE: &str = "Browse Stashes…";
        match self {
            Self::Waits(wait) => format!("{TITLE} · {wait}").into(),
            Self::Offered | Self::Refused => TITLE.into(),
        }
    }
}

/// Formats up to 10 recent repository paths into clean menu labels, adding a
/// parent folder suffix only when two recent folders share the same display name.
pub(super) fn recent_menu_labels(
    recents: &[PathBuf],
    project_names: &HashMap<PathBuf, String>,
) -> Vec<String> {
    let base_names: Vec<String> = recents
        .iter()
        .take(10)
        .map(|path| {
            let raw = project_names
                .get(path)
                .cloned()
                .or_else(|| {
                    path.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .filter(|n| !n.is_empty())
                })
                .unwrap_or_else(|| path.display().to_string());
            let cleaned = crate::sanitize_single_line_display(&raw, 120);
            if cleaned.is_empty() {
                "Repository".to_owned()
            } else {
                cleaned
            }
        })
        .collect();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for name in &base_names {
        *counts.entry(name.as_str()).or_insert(0) += 1;
    }
    base_names
        .iter()
        .zip(recents.iter().take(10))
        .map(|(name, path)| {
            if counts.get(name.as_str()).copied().unwrap_or(0) > 1
                && let Some(parent) = path
                    .parent()
                    .and_then(Path::file_name)
                    .map(|p| crate::sanitize_single_line_display(&p.to_string_lossy(), 80))
                    .filter(|p| !p.is_empty())
            {
                format!("{name} — {parent}")
            } else {
                name.clone()
            }
        })
        .collect()
}

/// Stable 64-bit hash of the recent-repository menu labels so `MenuState` and
/// `DockMenuState` only rebuild native AppKit menus when entries actually change.
pub(super) fn recent_labels_signature(labels: &[String]) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    labels.hash(&mut hasher);
    hasher.finish()
}

/// Maps index `0..10` to its typed recent-repository menu action.
pub(super) fn recent_repository_action(index: usize) -> Option<Box<dyn Action>> {
    match index {
        0 => Some(Box::new(OpenRecentRepository0)),
        1 => Some(Box::new(OpenRecentRepository1)),
        2 => Some(Box::new(OpenRecentRepository2)),
        3 => Some(Box::new(OpenRecentRepository3)),
        4 => Some(Box::new(OpenRecentRepository4)),
        5 => Some(Box::new(OpenRecentRepository5)),
        6 => Some(Box::new(OpenRecentRepository6)),
        7 => Some(Box::new(OpenRecentRepository7)),
        8 => Some(Box::new(OpenRecentRepository8)),
        9 => Some(Box::new(OpenRecentRepository9)),
        _ => None,
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct DockMenuState {
    signature: u64,
    busy: bool,
    installed: bool,
}
impl Global for DockMenuState {}

/// Updates the macOS Dock menu with recent repositories and quick window/open
/// commands, deduplicated against the last installed state so `MacPlatform`'s
/// internal menu action vector does not grow across frames.
pub(super) fn update_dock_menu(labels: &[String], busy: bool, cx: &mut App) {
    let signature = recent_labels_signature(labels);
    if let Some(current) = cx.try_global::<DockMenuState>()
        && current.installed
        && current.signature == signature
        && current.busy == busy
    {
        return;
    }
    cx.set_global(DockMenuState {
        signature,
        busy,
        installed: true,
    });
    let mut items: Vec<MenuItem> = Vec::new();
    for (index, label) in labels.iter().take(10).enumerate() {
        if let Some(act) = recent_repository_action(index) {
            items.push(MenuItem::Action {
                name: label.clone().into(),
                action: act,
                os_action: None,
                checked: false,
                disabled: busy,
            });
        }
    }
    if !items.is_empty() {
        items.push(MenuItem::separator());
    }
    items.push(MenuItem::Action {
        name: "Open Repository…".into(),
        action: Box::new(OpenRepository),
        os_action: None,
        checked: false,
        disabled: busy,
    });
    items.push(MenuItem::action("New Window", NewWindow));
    cx.set_dock_menu(items);
}

/// The native menus, built for `state` ([`MenuState`]), Browse Stashes…
/// as `stashes` stands, and `recent_labels` populating File → Open Recent.
pub(super) fn menus(
    state: MenuState,
    stashes: StashesItem,
    recent_labels: &[String],
    cx: &mut App,
) {
    let MenuState {
        has_window,
        repository,
        busy,
        other_window_busy,
        projects_refused,
        has_tab,
        fullscreen,
        can_check_for_updates,
        update_ready_on_quit,
        ..
    } = state;
    let busy = busy.is_some();
    let any_busy = busy || other_window_busy;
    let action = |label: &str, action: Box<dyn Action>, enabled: bool| MenuItem::Action {
        name: label.to_owned().into(),
        action,
        os_action: None,
        checked: false,
        disabled: !enabled,
    };
    let mut recent_items: Vec<MenuItem> = Vec::new();
    for (index, label) in recent_labels.iter().take(10).enumerate() {
        if let Some(act) = recent_repository_action(index) {
            recent_items.push(action(label, act, !busy));
        }
    }
    if recent_items.is_empty() {
        recent_items.push(action(
            "No Recent Repositories",
            Box::new(NoRecentRepositories),
            false,
        ));
    } else {
        recent_items.push(MenuItem::separator());
        recent_items.push(action(
            "Clear Menu",
            Box::new(ClearRecentRepositories),
            !any_busy,
        ));
    }
    cx.set_menus(vec![
        Menu::new("GitTurtle").items([
            MenuItem::action("About GitTurtle", ShowAbout),
            action(
                if update_ready_on_quit {
                    "Check for Updates… (Ready on Quit)"
                } else {
                    "Check for Updates…"
                },
                Box::new(CheckForUpdates),
                can_check_for_updates,
            ),
            MenuItem::separator(),
            MenuItem::action("Settings…", ShowSettings),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Hide GitTurtle", HideApplication),
            MenuItem::action("Hide Others", HideOtherApplications),
            MenuItem::action("Show All", ShowAllApplications),
            MenuItem::separator(),
            action("Quit GitTurtle", Box::new(Quit), !any_busy),
        ]),
        Menu::new("File").items([
            MenuItem::action("New Window", NewWindow),
            action("New Tab", Box::new(NewTab), !busy),
            action("Open Repository…", Box::new(OpenRepository), !busy),
            MenuItem::Submenu(Menu::new("Open Recent").items(recent_items)),
            action("Projects…", Box::new(ShowProjects), !projects_refused),
            MenuItem::separator(),
            action("Close Tab", Box::new(CloseRepositoryTab), has_tab && !busy),
            action("Close Window", Box::new(CloseWindow), has_window && !busy),
            MenuItem::separator(),
            action(
                if cfg!(target_os = "macos") {
                    "Reveal Repository in Finder"
                } else {
                    "Reveal Repository in File Manager"
                },
                Box::new(RevealRepository),
                repository,
            ),
            action(
                "Open Repository in Editor",
                Box::new(OpenEditor),
                repository,
            ),
            action(
                "Open Repository in Terminal",
                Box::new(OpenTerminal),
                repository,
            ),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            // Standard selectors reach Cocoa file-panel fields first; GPUI's
            // native delegate retains these same actions as its fallback.
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::Submenu(Menu::new("Find").items([
                action(
                    "Find in Comparison…",
                    Box::new(FindInComparison),
                    repository,
                ),
                action("Search Commits…", Box::new(Search), repository),
            ])),
        ]),
        Menu::new("View").items([
            action("Command Palette…", Box::new(ShowCommandPalette), has_window),
            action("History", Box::new(ShowHistory), repository),
            action("Working Changes", Box::new(ShowChanges), repository),
            action(
                "Quick Open File…",
                Box::new(QuickOpenFile),
                repository && !busy,
            ),
            action(
                "Compare Revisions…",
                Box::new(CompareRevisions),
                repository && !busy,
            ),
            // Among the repository's inspectors, after Compare Revisions…,
            // as the Linux Main Menu and the palette list it.
            action(
                &stashes.title(),
                Box::new(BrowseStashes),
                stashes == StashesItem::Offered,
            ),
            action("GitTurtle Activity…", Box::new(ShowActivity), has_window),
            action(
                "Refresh Local State",
                Box::new(Refresh),
                repository && !busy,
            ),
            MenuItem::separator(),
            action("Back", Box::new(BackHistory), repository),
            action("Toggle Sidebar", Box::new(ToggleSidebar), repository),
            action(
                "Toggle Project List",
                Box::new(ToggleProjectPane),
                has_window,
            ),
            MenuItem::separator(),
            action(
                if fullscreen {
                    "Exit Full Screen"
                } else {
                    "Enter Full Screen"
                },
                Box::new(ToggleFullScreen),
                has_window,
            ),
        ]),
        Menu::new("Window").items([
            action("Minimize", Box::new(MinimizeWindow), has_window),
            action("Zoom", Box::new(ZoomWindow), has_window),
            MenuItem::separator(),
            action("Bring All to Front", Box::new(BringAllToFront), has_window),
        ]),
        Menu::new("Help").items([MenuItem::action("Keyboard Shortcuts", ShortcutHelp)]),
    ]);
}

#[cfg(test)]
thread_local! {
    /// How many times [`GitTurtle::apply_appearance`] has run on this
    /// thread, for tests that count theme applications.
    static APPEARANCE_APPLIED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Theme applications through [`GitTurtle::apply_appearance`] so far on
/// this thread.
#[cfg(test)]
pub(crate) fn appearance_applications() -> usize {
    APPEARANCE_APPLIED.with(std::cell::Cell::get)
}

impl GitTurtle {
    /// Builds the native menus again where what they read
    /// ([`MenuState`]) has changed since this window last built them,
    /// Browse Stashes… then offered or refused for the palette's reason and
    /// waiting as the Linux Main Menu's item waits
    /// ([`Self::stashes_menu_wait`]). Called as each frame is built: what it
    /// compares is a few fields, and the palette's reason, which clones the
    /// selection's scope, is read only as they change.
    pub(super) fn update_native_menus(&mut self, window: &Window, cx: &mut App) {
        let recent_paths = self.hub.read(cx).recent().to_vec();
        let recent_labels = recent_menu_labels(&recent_paths, &self.project_names);
        let mut state = self.menu_state(cx);
        state.other_window_busy =
            crate::any_window_operation_busy_excluding(Some(window.window_handle()), cx);
        state.fullscreen = window.is_fullscreen();
        state.recent_signature = recent_labels_signature(&recent_labels);
        if self.menu_state.map(|s| s.recent_signature) != Some(state.recent_signature) {
            crate::update_cached_recent_repositories(recent_paths, recent_labels.clone(), cx);
        }
        update_dock_menu(
            &recent_labels,
            state.busy.is_some() || state.other_window_busy,
            cx,
        );
        if self.menu_state == Some(state) {
            return;
        }
        let reason = self.menu_command_reason(command_palette::CommandId::Stashes, window, cx);
        let stashes = match (reason, self.stashes_menu_wait(reason)) {
            (None, _) => StashesItem::Offered,
            // The wait is the running write's label, or the refresh after
            // it once it has ended (`menu_wait`).
            (Some(_), Some(_)) => StashesItem::Waits(
                self.operation_busy
                    .unwrap_or(crate::workspace::REFRESHING_ROWS),
            ),
            (Some(_), None) => StashesItem::Refused,
        };
        menus(state, stashes, &recent_labels, cx);
        self.menu_state = Some(state);
    }

    /// What the menus read now ([`MenuState`]): a few fields, which every
    /// reason the menu bar's items and the Linux Main Menu's rows are
    /// refused for, and every wait they state, are read from.
    pub(super) fn menu_state(&self, cx: &App) -> MenuState {
        let updater = crate::updater::AppUpdater::snapshot(cx);
        MenuState {
            has_window: true,
            repository: self.repository.is_some(),
            busy: self.operation_busy,
            other_window_busy: false,
            projects_refused: self.projects_refusal().0,
            workspace: self.page == AppPage::Repository,
            unsettled: self.write_unsettled(),
            unavailable: self.shown_tab_unavailable(),
            has_tab: self.repository_tabs.active.is_some(),
            fullscreen: false,
            recent_signature: 0,
            can_check_for_updates: !updater.draining_for_restart,
            update_ready_on_quit: updater.ready_on_quit.is_some(),
        }
    }

    /// Why Browse stashes… waits in a menu while the palette refuses it
    /// for `reason`: as the Working Changes Actions menu's item waits, for
    /// a write and through the reload after it, stating the write's label
    /// at the row's end and "available when … finishes" in its name. Its
    /// reason is the palette's, the write's while one refuses it; refused
    /// for a reason of its own, as on another page, it states no wait. The
    /// Linux Main Menu's row and the menu bar's View ▸ Browse Stashes… both
    /// read it.
    pub(super) fn stashes_menu_wait(
        &self,
        reason: Option<&'static str>,
    ) -> Option<native_accessibility::MenuWait> {
        self.menu_wait().filter(|_| {
            reason == Some(crate::workspace::REFRESHING_ROWS_REASON)
                || (self.operation_busy.is_some() && reason == Some(self.busy_reason()))
        })
    }

    pub(super) fn effective_theme(&self, cx: &App) -> appearance::custom::ResolvedTheme {
        self.settings.effective_theme(cx, &self.custom_themes)
    }
    /// The one appearance application path: a Settings switch, a system
    /// appearance change and every theme-editor live-preview edit end here.
    ///
    /// Invalidation is this view's `cx.notify()` below and the Settings
    /// page's ([`settings::SettingsPage`], a cached view the palette recolors
    /// too), not `Window::refresh`. Both draw the window once, but a refresh
    /// also bars GPUI's cached-view reuse for that frame, and the twenty theme
    /// miniatures in Settings ([`settings::ThemePreviewBody`]) show their own
    /// built-in palette: a palette change recolors the window around them
    /// without altering a pixel they draw. Reusing them is most of the
    /// difference between the frame budget and a full rebuild of the picker.
    pub(super) fn apply_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The desktop's Omarchy theme is followed while it is the selection
        // (and watched, too, while Settings shows its card).
        #[cfg(target_os = "linux")]
        appearance::omarchy::follow(
            self.settings.theme == appearance::custom::ThemeSelection::Omarchy,
            cx,
        );
        // An open theme editor shows its draft through the same path.
        match self.theme_editor.preview() {
            Some(draft) => draft.apply(draft.is_light(), None, cx),
            None => self.effective_theme(cx).apply(None, cx),
        }
        // Either palette takes More contrast while it is on.
        self.applied_contrast = appearance::more_contrast(cx);
        let dark_mermaid = gpui_kit::component::Theme::global(cx).mode.is_dark();
        let mermaid_mode_changed = self.worker.preview_options().dark_mermaid != dark_mermaid;
        self.worker.set_dark_mermaid(dark_mermaid);
        if mermaid_mode_changed
            && self.page == AppPage::Repository
            && matches!(
                self.content.as_deref(),
                Some(Content::Text {
                    diagrams: Some(_),
                    ..
                })
            )
        {
            match self.mode {
                WorkspaceMode::Compare => {
                    if let Some(index) = self.selected_file {
                        self.load_file(index, window, cx);
                    }
                }
                WorkspaceMode::Working => {
                    if let Some((index, area)) = self.working_selected {
                        self.select_working(index, area, window, cx);
                    }
                }
                WorkspaceMode::History => {}
            }
        }
        #[cfg(test)]
        APPEARANCE_APPLIED.with(|applied| applied.set(applied.get() + 1));
        appearance::sync_text_sizes(
            self.settings.interface_text_size,
            self.settings.code_text_size,
            window,
            cx,
        );
        if let (Some(collection), Some(Content::Text { presentation, .. })) =
            (&self.patch_decoration, self.content.as_deref())
        {
            text::refresh_theme(collection, presentation, cx);
        }
        if let Some(split) = &self.split_view {
            split.update(cx, |view, cx| view.refresh_theme(cx));
        }
        self.file_history.refresh_theme(cx);
        self.revision_inspection.refresh_theme(cx);
        self.notify_settings_page(cx);
        cx.notify();
    }
    pub(super) fn open_external_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.repository.as_ref().map(|repo| repo.path().to_owned()) else {
            return;
        };
        let submitted_path = path.clone();
        let editor = self.settings.external_editor.trim().to_owned();
        let response = self
            .preferences_writer
            .submit_read(move || open_in_editor(&editor, &path));
        cx.spawn_in(window, async move |this, cx| {
            let result = response.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.repository.as_ref().map(|repo| repo.path())
                    != Some(submitted_path.as_path())
                {
                    return;
                }
                this.operation_notice = Some(match result {
                    Ok(Ok(Some(Opened::Configured))) => {
                        "Sent this repository to the configured editor.".into()
                    }
                    Ok(Ok(Some(Opened::Omarchy))) => {
                        "Sent this repository to your Omarchy editor.".into()
                    }
                    Ok(Ok(None)) => {
                        this.show_settings(window, cx);
                        EDITOR_NEEDED.into()
                    }
                    Ok(Err(error)) => error.to_string(),
                    Err(_) => "The editor launcher stopped before reporting a result.".into(),
                });
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn open_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.repository.as_ref().map(|repo| repo.path().to_owned()) else {
            return;
        };
        let submitted_path = path.clone();
        let terminal = self.settings.external_terminal.trim().to_owned();
        let response = self
            .preferences_writer
            .submit_read(move || open_terminal_with(&terminal, &path));
        cx.spawn_in(window, async move |this, cx| {
            let result = response.await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.repository.as_ref().map(|repo| repo.path())
                    != Some(submitted_path.as_path())
                {
                    return;
                }
                this.operation_notice = Some(match result {
                    Ok(Ok(())) => "Opened a terminal in this repository.".into(),
                    Ok(Err(error)) => error.to_string(),
                    Err(_) => "The terminal launcher stopped before reporting a result.".into(),
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn open_repo_file_in_editor(
        &mut self,
        relative_path: PathBuf,
        line: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo_root) = self.repository.as_ref().map(|repo| repo.path().to_owned()) else {
            return;
        };
        let Some(full_path) = safe_repo_file_path(&repo_root, &relative_path) else {
            self.operation_notice =
                Some("This path cannot be opened outside the repository working folder.".into());
            cx.notify();
            return;
        };
        let submitted_path = repo_root.clone();
        let editor = self.settings.external_editor.trim().to_owned();
        let terminal = self.settings.external_terminal.trim().to_owned();
        let response = self.preferences_writer.submit_read(move || {
            open_file_in_editor(&editor, &terminal, &repo_root, &full_path, line)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = response.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.repository.as_ref().map(|repo| repo.path())
                    != Some(submitted_path.as_path())
                {
                    return;
                }
                match result {
                    Ok(Ok(Some(Opened::Configured))) => {
                        this.operation_notice =
                            Some("Opened file in the configured editor.".into());
                    }
                    Ok(Ok(Some(Opened::Omarchy))) => {
                        this.operation_notice = Some("Opened file in your Omarchy editor.".into());
                    }
                    Ok(Ok(None)) => {
                        this.show_settings(window, cx);
                        this.operation_notice = Some(EDITOR_NEEDED.into());
                    }
                    Ok(Err(error)) => {
                        this.operation_notice = Some(error.to_string());
                    }
                    Err(_) => {
                        this.operation_notice =
                            Some("The editor launcher stopped before reporting a result.".into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn reveal_repo_file_in_manager(
        &mut self,
        relative_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo_root) = self.repository.as_ref().map(|repo| repo.path().to_owned()) else {
            return;
        };
        let Some(full_path) = safe_repo_file_path(&repo_root, &relative_path) else {
            self.operation_notice =
                Some("This path cannot be revealed outside the repository working folder.".into());
            cx.notify();
            return;
        };
        let submitted_path = repo_root.clone();
        let check_root = repo_root;
        let check_path = full_path.clone();
        let response = self
            .preferences_writer
            .submit_read(move || verify_no_symlink_components(&check_root, &check_path, false));
        cx.spawn_in(window, async move |this, cx| {
            let result = response.await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.repository.as_ref().map(|repo| repo.path())
                    != Some(submitted_path.as_path())
                {
                    return;
                }
                match result {
                    Ok(Ok(())) => cx.reveal_path(&full_path),
                    Ok(Err(error)) => {
                        this.operation_notice = Some(error.to_string());
                        cx.notify();
                    }
                    Err(_) => {}
                }
            });
        })
        .detach();
    }
    pub(super) fn shortcut_help(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        shortcuts::open_help(&mut self.dialog_hints, window, cx);
    }
    pub(super) fn about(&self, window: &mut Window, cx: &mut Context<Self>) {
        // Diagnostics report fixed keys only (`build_info::DisplaySettings`
        // states the rule): a custom theme reports its base, so a user-chosen
        // theme name never enters a copied bug report, and the Omarchy theme
        // reports "omarchy", not the desktop theme's name. Reduce motion and
        // Increase contrast report the choice and what the window does now.
        use appearance::custom::ThemeSelection;
        let theme = match self.effective_theme(cx).selection {
            ThemeSelection::Custom(id) => ThemeSelection::BuiltIn(
                self.custom_themes
                    .iter()
                    .find(|theme| theme.id == id)
                    .map_or_else(appearance::ThemeChoice::default, |theme| theme.base),
            ),
            selection => selection,
        };
        let report = build_info::diagnostics(&build_info::DisplaySettings {
            scale_factor: window.scale_factor(),
            theme,
            follow_system: self.settings.follow_system,
            density: self.settings.density,
            interface_text_size: self.settings.interface_text_size,
            code_text_size: self.settings.code_text_size,
            system_code_font: self.settings.system_code_font,
            reduce_motion: (self.settings.reduce_motion, cx.reduce_motion()),
            increase_contrast: (
                self.settings.increase_contrast,
                appearance::more_contrast(cx),
            ),
        });
        bind_about_keys(cx);
        let details = cx.new(|_| AboutDetails {
            report,
            body: FocusReveal::new(Trigger::Keyboard),
        });
        // The dialog bounds every dialog keeps (DESIGN.md, "One responsive
        // order"): its own 550 px, narrowed to the window less the dialog
        // margin on either side, and its height capped above the status bar.
        // At a literal 550 px scaled with the text, it was 761 px wide at 18
        // pt and started 150 px left of a 461 px window.
        window.open_alert_dialog(cx, move |dialog, window, _| {
            dialog
                .title("About GitTurtle")
                .description("A native Git workspace for history inspection and everyday Git work.")
                .width(appearance::dialog_width(appearance::ui_size(550.), window))
                .max_h(appearance::dialog_max_height(window))
                // In the dialog's content rather than its scrolling body,
                // whose scroller lays what it holds out at full height: here
                // the details take what the cap leaves below the title and
                // above Done, which stays drawn, and scroll the rest.
                .content({
                    let details = details.clone();
                    move |content, _, _| content.min_h_0().child(details.clone())
                })
                .footer(crate::tags::dialog_footer("Done", None))
        });
    }
}

/// Copy bug diagnostics' key context, where Enter is bound to no action, so
/// the dialog's Done binding leaves its key-down to the button
/// ([`AboutDetails::copy_key`]), as the GitHub panel's buttons do.
const COPY_KEYS: &str = "GitTurtleAboutCopy";

#[derive(Default)]
struct AboutBindings;
impl gpui_kit::Global for AboutBindings {}

/// Binds [`COPY_KEYS`] once, as About first opens.
fn bind_about_keys(cx: &mut App) {
    if cx.try_global::<AboutBindings>().is_some() {
        return;
    }
    cx.set_global(AboutBindings);
    cx.bind_keys([KeyBinding::new(
        "enter",
        gpui_kit::NoAction,
        Some(COPY_KEYS),
    )]);
}

struct AboutDetails {
    report: String,
    /// The details' scroll, which brings Copy bug diagnostics whole into
    /// view, ring included, as the keyboard moves focus onto it.
    body: FocusReveal,
}

impl AboutDetails {
    /// Copy bug diagnostics' mark, keyed by the report it copies.
    fn diagnostics_mark(&self) -> copy_feedback::Mark {
        copy_feedback::Mark::new("copy-bug-diagnostics", &self.report)
    }

    /// Copies the report and marks Copy bug diagnostics Copied: a click, or
    /// Enter or Space on the focused button.
    fn copy_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let report = self.report.clone();
        copy_feedback::copy(
            window,
            cx,
            Some(self.diagnostics_mark()),
            "bug diagnostics",
            report,
        );
    }

    /// Enter on the focused button copies once per press, as the key goes
    /// down, never on a held key's repeats, under X11 too, where they arrive
    /// as fresh presses that repeat the press the toolkit recorded
    /// (`enter_press_is_repeat`), as a dialog's Buttons act. The key goes no
    /// further, so GPUI's key-up activation copies nothing more. Bound to
    /// the dialog's Done, Enter closed About and copied nothing; taken as
    /// its Confirm, each repeat copied again; refused only when marked
    /// held, each X11 repeat copied again and said Copied again.
    fn copy_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key != "enter" || event.keystroke.modifiers.modified() {
            return;
        }
        if !event.is_held && !gpui_kit::base::enter_press_is_repeat(window, cx) {
            self.copy_report(window, cx);
        }
        cx.stop_propagation();
    }
}

impl Render for AboutDetails {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let revision = &build_info::REVISION[..build_info::REVISION.len().min(12)];
        // The details have no height of their own: they shrink to what the
        // dialog's cap leaves them and scroll past it, cued by their
        // scrollbar. They keep the focus ring's room at their sides, given
        // back through their margin, so nothing moves sideways, and below the
        // button, so Copy bug diagnostics' ring is never cut by their clip
        // (it was cut at both sides and its foot). With a literal height, the
        // viewport less 230 px, they ended 171.5 px down at 18 pt in a 461 ×
        // 490 window, half a pixel into the button's top: it drew nothing of
        // its label, a click on it met no hitbox, and Tab left it there.
        let room = appearance::button_ring_room(cx);
        self.body.reveal(window, cx);
        let copy = self.body.focus("copy-bug-diagnostics", cx);
        // Copy bug diagnostics, a ghost Button at the dialog's text edge,
        // stands its icon on that edge, its frame its pull before it
        // (DESIGN.md, "One left edge"), so the details' left side keeps the
        // pull with the ring's room, given back through their margin.
        let lead = crate::ghost_pull(window) + room;
        let cue = crate::tags::ScrollCue::revealing(&self.body, room);
        cue.list(div()
            .on_children_prepainted(cue.observe(self.body.observe()))
            .id("about-gitturtle-details")
            .debug_selector(|| "about-gitturtle-details".into())
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(self.body.scroll())
            .px(room)
            .mx(-room)
            .pl(lead)
            .ml(-lead)
            .pb(room)
            .flex()
            .flex_col()
            .gap_2()
            .text_size(appearance::ui_text(12.))
            .child(
                native_accessibility::static_text(
                    div().id("about-gitturtle-version"),
                    build_info::summary(),
                )
                .child(format!("Version {} · Preview", build_info::VERSION)),
            )
            .child(
                div().text_color(rgb(palette(cx).muted))
                    .child(format!("Source {revision} · {}", build_info::TREE)),
            )
            .child(
                div().text_color(rgb(palette(cx).muted))
                    .child(format!("{} · {} build", build_info::TARGET, build_info::PROFILE)),
            )
            .child(
                div().text_color(rgb(palette(cx).muted))
                    .child("Bug diagnostics include build and display settings. Repository paths, file content and account details are omitted."),
            )
            // Enter on the focused button is its own, as Space is, not the
            // dialog's Done (`copy_key`).
            .child(crate::edge_row(window).key_context(COPY_KEYS).capture_key_down(cx.listener(Self::copy_key)).on_children_prepainted(self.body.control(copy.clone(), room)).child(
                copy_feedback::copy_button(self.diagnostics_mark(), "Copy bug diagnostics", "", cx)
                    .track_focus(&copy)
                    .flex_shrink(1.)
                    .on_click(cx.listener(|this, _, window, cx| this.copy_report(window, cx))),
            )), "about-gitturtle-details-scrollbar")
        .min_h_0()
    }
}

/// Where `open_in_editor` sent a folder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Opened {
    /// The editor named in Settings.
    Configured,
    /// The editor Omarchy launches (`omarchy launch editor`).
    Omarchy,
}

/// Shown, with Settings, when no editor can open a folder.
pub(super) const EDITOR_NEEDED: &str = if cfg!(target_os = "macos") {
    "Choose your editor in Settings → Projects, using its application name."
} else {
    "Choose your editor in Settings → Projects, using its executable name or path."
};

/// Hands `path` to the person's editor: the one named in Settings, else on
/// Omarchy the editor `omarchy launch editor` opens, which runs a terminal
/// editor such as Neovim in the default terminal. `None` when neither is
/// available. It searches the `PATH` and spawns, so it runs on a worker.
pub(super) fn open_in_editor(configured: &str, path: &Path) -> anyhow::Result<Option<Opened>> {
    let Some((command, opened)) = editor_command(configured, path, &LaunchEnvironment::current())
    else {
        return Ok(None);
    };
    launch(
        command,
        "Could not open editor",
        "macOS could not open the configured editor. Check its application name or choose the installed .app path in Settings.",
    )?;
    Ok(Some(opened))
}

/// Opens a terminal in `path`: the configured terminal when set in Settings,
/// else Terminal on macOS; on Linux `xdg-terminal-exec`, `$TERMINAL`, or
/// `x-terminal-emulator`. Runs on a worker.
pub(super) fn open_terminal_with(configured: &str, path: &Path) -> anyhow::Result<()> {
    launch(
        terminal_command_with(configured, path, &LaunchEnvironment::current())?,
        "Could not open a terminal",
        "macOS could not open the configured terminal.",
    )
}

pub(super) fn safe_repo_file_path(repo_root: &Path, relative_path: &Path) -> Option<PathBuf> {
    if relative_path.as_os_str().is_empty() || relative_path.is_absolute() {
        return None;
    }
    for component in relative_path.components() {
        if !matches!(component, std::path::Component::Normal(_)) {
            return None;
        }
    }
    Some(repo_root.join(relative_path))
}

fn verify_no_symlink_components(
    repo_root: &Path,
    file_path: &Path,
    require_regular_file: bool,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        repo_root.is_absolute(),
        "Repository root must be an absolute path."
    );
    let relative = file_path.strip_prefix(repo_root).map_err(|_| {
        anyhow::anyhow!("This path cannot be opened outside the repository working folder.")
    })?;
    anyhow::ensure!(
        !relative.as_os_str().is_empty(),
        "Refused to open an empty repository path."
    );
    let components: Vec<_> = relative.components().collect();
    let last_index = components.len().saturating_sub(1);
    let mut cursor = repo_root.to_path_buf();
    for (idx, component) in components.into_iter().enumerate() {
        let std::path::Component::Normal(part) = component else {
            anyhow::bail!("This path cannot be opened outside the repository working folder.");
        };
        cursor.push(part);
        let meta = std::fs::symlink_metadata(&cursor).map_err(|error| {
            anyhow::anyhow!(
                "Cannot inspect {} before opening: {error}",
                cursor.display()
            )
        })?;
        anyhow::ensure!(
            !meta.file_type().is_symlink(),
            "Stored symlinks are not opened or revealed automatically."
        );
        if idx < last_index {
            anyhow::ensure!(
                meta.file_type().is_dir(),
                "Cannot traverse non-directory component {}.",
                cursor.display()
            );
        } else if require_regular_file {
            anyhow::ensure!(
                meta.file_type().is_file(),
                "Only regular files can be opened directly in an external editor."
            );
        } else {
            anyhow::ensure!(
                meta.file_type().is_file() || meta.file_type().is_dir(),
                "Special filesystem entries cannot be revealed automatically."
            );
        }
    }
    Ok(())
}

/// Opens a repository file (optionally at a 1-based line number) in the
/// configured editor or Omarchy editor, rejecting symlinks and running
/// without any shell interpolation.
pub(super) fn open_file_in_editor(
    configured: &str,
    configured_terminal: &str,
    repo_root: &Path,
    file_path: &Path,
    line: Option<usize>,
) -> anyhow::Result<Option<Opened>> {
    verify_no_symlink_components(repo_root, file_path, true)?;
    let Some((command, opened)) = file_editor_command(
        configured,
        configured_terminal,
        repo_root,
        file_path,
        line,
        &LaunchEnvironment::current(),
    )?
    else {
        return Ok(None);
    };
    launch(
        command,
        "Could not open file in editor",
        "macOS could not open the configured editor. Check its application name or path in Settings.",
    )?;
    Ok(Some(opened))
}

/// What a launcher reads from the process environment.
struct LaunchEnvironment {
    path: Option<std::ffi::OsString>,
    terminal: Option<std::ffi::OsString>,
    /// Where Omarchy 4 and 3 install their commands, for a `PATH` without them.
    omarchy: Vec<PathBuf>,
}

impl LaunchEnvironment {
    fn current() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|home| home.is_absolute());
        #[cfg(target_os = "macos")]
        let path = Some(gitturtle_core::augmented_macos_path(
            std::env::var_os("PATH").as_deref(),
        ));
        #[cfg(not(target_os = "macos"))]
        let path = std::env::var_os("PATH");
        let xdg_data_omarchy = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join("omarchy/bin"));
        let home_omarchy = home
            .map(|home| home.join(".local/share/omarchy/bin"))
            .filter(|path| xdg_data_omarchy.as_ref() != Some(path));
        Self {
            path,
            terminal: std::env::var_os("TERMINAL").filter(|value| !value.is_empty()),
            omarchy: std::iter::once(PathBuf::from("/usr/share/omarchy/bin"))
                .chain(xdg_data_omarchy)
                .chain(home_omarchy)
                .collect(),
        }
    }

    /// The first executable named `program` in the `PATH`.
    fn find(&self, program: &str) -> Option<PathBuf> {
        std::env::split_paths(self.path.as_ref()?)
            .filter(|directory| directory.is_absolute())
            .map(|directory| directory.join(program))
            .find(|candidate| is_executable(candidate))
    }
}

fn editor_working_dir(path: &Path) -> &Path {
    if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    }
}

fn editor_command(
    configured: &str,
    path: &Path,
    environment: &LaunchEnvironment,
) -> Option<(std::process::Command, Opened)> {
    let (mut command, opened) = if !configured.is_empty() {
        let command = if cfg!(target_os = "macos") {
            let mut command = std::process::Command::new("/usr/bin/open");
            command.args(["-a", configured, "--"]);
            command
        } else {
            std::process::Command::new(configured)
        };
        (command, Opened::Configured)
    } else {
        (omarchy_editor(environment)?, Opened::Omarchy)
    };
    // A terminal editor such as Neovim works in its working directory; never
    // pass a file path as current_dir (which fails with ENOTDIR).
    command.arg(path).current_dir(editor_working_dir(path));
    Some((command, opened))
}

fn editor_basename(configured: &str) -> String {
    let trimmed = configured.trim().trim_end_matches(".app");
    Path::new(trimmed)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(trimmed)
        .to_ascii_lowercase()
}

fn is_tui_editor(name: &str) -> bool {
    matches!(
        name,
        "nvim" | "vim" | "vi" | "nano" | "emacs" | "micro" | "kak" | "hx" | "helix"
    )
}

fn file_editor_command(
    configured: &str,
    configured_terminal: &str,
    repo_root: &Path,
    file_path: &Path,
    line: Option<usize>,
    environment: &LaunchEnvironment,
) -> anyhow::Result<Option<(std::process::Command, Opened)>> {
    anyhow::ensure!(
        repo_root.is_absolute() && file_path.is_absolute(),
        "Editor handoff requires absolute repository and file paths."
    );
    let configured = configured.trim();
    if configured.is_empty() {
        let Some(mut command) = omarchy_editor(environment) else {
            return Ok(None);
        };
        command.arg(file_path).current_dir(repo_root);
        return Ok(Some((command, Opened::Omarchy)));
    }
    let name = editor_basename(configured);
    let line = line.filter(|line| *line > 0);
    let file_str = file_path.as_os_str();
    let with_colon = |line: usize| {
        let mut arg = file_str.to_os_string();
        arg.push(format!(":{line}"));
        arg
    };

    if cfg!(target_os = "macos") {
        // Prefer known CLI shims on PATH when jumping to a specific line;
        // otherwise delegate cleanly to `/usr/bin/open -a <configured> -- <file>`.
        let cli_for_line = match name.as_str() {
            "visual studio code" | "code" => Some(("code", true)),
            "visual studio code - insiders" | "code-insiders" => Some(("code-insiders", true)),
            "vscodium" | "codium" => Some(("codium", true)),
            "cursor" => Some(("cursor", true)),
            "windsurf" => Some(("windsurf", true)),
            "zed" => Some(("zed", false)),
            "sublime text" | "subl" => Some(("subl", false)),
            _ => None,
        };
        if let (Some(line), Some((cli, use_goto))) = (line, cli_for_line)
            && let Some(program) = environment.find(cli)
        {
            let mut command = std::process::Command::new(program);
            gitturtle_core::apply_platform_path(&mut command);
            if use_goto {
                command.arg("--goto").arg(with_colon(line));
            } else {
                command.arg(with_colon(line));
            }
            command.current_dir(repo_root);
            return Ok(Some((command, Opened::Configured)));
        }
        let mut command = std::process::Command::new("/usr/bin/open");
        command
            .args(["-a", configured, "--"])
            .arg(file_path)
            .current_dir(repo_root);
        return Ok(Some((command, Opened::Configured)));
    }

    if is_tui_editor(&name) {
        let mut editor_args: Vec<std::ffi::OsString> = Vec::new();
        if matches!(name.as_str(), "hx" | "helix") {
            editor_args.push(std::ffi::OsString::from("--"));
            if let Some(line) = line {
                editor_args.push(with_colon(line));
            } else {
                editor_args.push(file_str.to_os_string());
            }
        } else {
            if let Some(line) = line {
                editor_args.push(std::ffi::OsString::from(format!("+{line}")));
            }
            editor_args.push(std::ffi::OsString::from("--"));
            editor_args.push(file_str.to_os_string());
        }
        let command = terminal_exec_command(
            configured_terminal.trim(),
            repo_root,
            configured,
            &editor_args,
            environment,
        )?;
        return Ok(Some((command, Opened::Configured)));
    }

    let mut command = std::process::Command::new(configured);
    match name.as_str() {
        "code" | "code-insiders" | "codium" | "cursor" | "windsurf" => {
            if let Some(line) = line {
                command.arg("--goto").arg(with_colon(line));
            } else {
                command.arg("--").arg(file_path);
            }
        }
        "zed" | "subl" | "sublime" => {
            command.arg("--");
            if let Some(line) = line {
                command.arg(with_colon(line));
            } else {
                command.arg(file_path);
            }
        }
        "idea" | "goland" | "rustrover" | "clion" | "pycharm" | "webstorm" | "rubymine"
        | "phpstorm" | "fleet" => {
            if let Some(line) = line {
                command.arg("--line").arg(line.to_string());
            }
            command.arg(file_path);
        }
        "kate" | "mate" => {
            if let Some(line) = line {
                command.arg("-l").arg(line.to_string());
            }
            command.arg("--").arg(file_path);
        }
        _ => {
            command.arg(file_path);
        }
    }
    command.current_dir(repo_root);
    Ok(Some((command, Opened::Configured)))
}

fn terminal_exec_command(
    configured_terminal: &str,
    dir: &Path,
    program: &str,
    args: &[std::ffi::OsString],
    environment: &LaunchEnvironment,
) -> anyhow::Result<std::process::Command> {
    let mut command = if !configured_terminal.is_empty() {
        let mut command = std::process::Command::new(configured_terminal);
        command.arg("-e").arg(program).args(args);
        command
    } else if let Some(exec) = environment.find("xdg-terminal-exec") {
        let mut command = std::process::Command::new(exec);
        let mut directory = std::ffi::OsString::from("--dir=");
        directory.push(dir);
        command.arg(directory).arg("--").arg(program).args(args);
        command
    } else if let Some(terminal) = &environment.terminal {
        let mut command = std::process::Command::new(terminal);
        command.arg("-e").arg(program).args(args);
        command
    } else if let Some(exec) = environment.find("x-terminal-emulator") {
        let mut command = std::process::Command::new(exec);
        command.arg("-e").arg(program).args(args);
        command
    } else {
        anyhow::bail!(
            "No terminal was found to run {program}. Set External terminal in Settings → Projects, or install xdg-terminal-exec."
        );
    };
    command.current_dir(dir);
    Ok(command)
}

#[cfg(all(test, target_os = "linux"))]
fn terminal_command(
    path: &Path,
    environment: &LaunchEnvironment,
) -> anyhow::Result<std::process::Command> {
    terminal_command_with("", path, environment)
}

/// Known macOS terminal applications probed once for the Settings preset picker.
pub(super) fn detected_macos_terminals() -> &'static [(&'static str, &'static str)] {
    #[cfg(target_os = "macos")]
    {
        static DETECTED: std::sync::OnceLock<Vec<(&'static str, &'static str)>> =
            std::sync::OnceLock::new();
        DETECTED.get_or_init(|| {
            const CANDIDATES: &[(&str, &str, &[&str])] = &[
                (
                    "Terminal",
                    "",
                    &["/System/Applications/Utilities/Terminal.app"],
                ),
                ("Ghostty", "Ghostty", &["/Applications/Ghostty.app"]),
                ("iTerm2", "iTerm", &["/Applications/iTerm.app"]),
                ("Warp", "Warp", &["/Applications/Warp.app"]),
                ("WezTerm", "WezTerm", &["/Applications/WezTerm.app"]),
                ("Kitty", "kitty", &["/Applications/kitty.app"]),
                ("Alacritty", "Alacritty", &["/Applications/Alacritty.app"]),
            ];
            let home = std::env::var_os("HOME").map(PathBuf::from);
            CANDIDATES
                .iter()
                .filter(|(_, _, paths)| {
                    paths.iter().any(|p| Path::new(p).exists())
                        || home.as_ref().is_some_and(|h| {
                            paths.iter().any(|p| {
                                p.strip_prefix("/Applications/")
                                    .is_some_and(|rel| h.join("Applications").join(rel).exists())
                            })
                        })
                })
                .map(|(label, value, _)| (*label, *value))
                .collect()
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        &[]
    }
}

/// Builds the macOS `/usr/bin/open` command for opening a repository folder in
/// the configured terminal (normalizing common aliases and working-directory
/// flags for Alacritty and Kitty).
pub(super) fn macos_terminal_command(configured: &str, path: &Path) -> std::process::Command {
    let trimmed = configured.trim();
    let lower = trimmed.to_ascii_lowercase();
    let mut command = std::process::Command::new("/usr/bin/open");
    match lower.as_str() {
        "" | "terminal" | "terminal.app" => {
            command.args(["-a", "Terminal", "--"]).arg(path);
        }
        "iterm2" | "iterm2.app" | "iterm" | "iterm.app" => {
            command.args(["-a", "iTerm", "--"]).arg(path);
        }
        "alacritty" | "alacritty.app" => {
            command
                .args(["-na", "Alacritty", "--args", "--working-directory"])
                .arg(path);
        }
        "kitty" | "kitty.app" => {
            command
                .args(["-na", "kitty", "--args", "--directory"])
                .arg(path);
        }
        _ => {
            command.args(["-a", trimmed, "--"]).arg(path);
        }
    }
    command
}

fn terminal_command_with(
    configured: &str,
    path: &Path,
    environment: &LaunchEnvironment,
) -> anyhow::Result<std::process::Command> {
    let configured = configured.trim();
    let mut command = if cfg!(target_os = "macos") {
        macos_terminal_command(configured, path)
    } else if !configured.is_empty() {
        std::process::Command::new(configured)
    } else if let Some(program) = environment.find("xdg-terminal-exec") {
        let mut command = std::process::Command::new(program);
        let mut directory = std::ffi::OsString::from("--dir=");
        directory.push(path);
        command.arg(directory);
        command
    } else if let Some(terminal) = &environment.terminal {
        std::process::Command::new(terminal)
    } else if let Some(program) = environment.find("x-terminal-emulator") {
        std::process::Command::new(program)
    } else {
        anyhow::bail!(
            "No default terminal was found. Configure External terminal in Settings → Projects, install xdg-terminal-exec, or set TERMINAL."
        );
    };
    command.current_dir(path);
    Ok(command)
}

/// Starts `command` in its own process group with no standard streams. macOS's
/// `open` reports within 10 s whether the application opened; on Linux the
/// launched program may keep running, so it is only reaped.
fn launch(
    mut command: std::process::Command,
    spawn_failure: &str,
    macos_failure: &str,
) -> anyhow::Result<()> {
    use std::os::unix::process::CommandExt as _;
    let mut child = command
        .process_group(0)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|error| anyhow::anyhow!("{spawn_failure}: {error}"))?;
    if cfg!(target_os = "macos") {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if let Some(status) = child.try_wait()? {
                anyhow::ensure!(status.success(), "{macos_failure}");
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                anyhow::bail!(
                    "The macOS launcher did not report a result. Check whether it opened before trying again."
                );
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Omarchy's `omarchy-launch-editor`, which `omarchy launch editor` runs, on
/// the `PATH` or where Omarchy 4 or 3 installs it. Its directory leads the
/// child's `PATH`, since the script calls Omarchy's other commands.
fn omarchy_editor(environment: &LaunchEnvironment) -> Option<std::process::Command> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    const LAUNCHER: &str = "omarchy-launch-editor";
    let launcher = environment.find(LAUNCHER).or_else(|| {
        environment
            .omarchy
            .iter()
            .map(|directory| directory.join(LAUNCHER))
            .find(|candidate| is_executable(candidate))
    })?;
    let mut command = std::process::Command::new(&launcher);
    let inherited = environment.path.clone().unwrap_or_default();
    let path = std::env::join_paths(
        launcher
            .parent()
            .map(Path::to_owned)
            .into_iter()
            .chain(std::env::split_paths(&inherited)),
    );
    if let Ok(path) = path {
        command.env("PATH", path);
    }
    Some(command)
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(all(test, target_os = "linux"))]
mod launcher_tests {
    use super::*;
    use core::prelude::v1::test;
    use std::os::unix::fs::PermissionsExt as _;

    /// An executable shell script named `name` in `directory`.
    fn program(directory: &Path, name: &str, body: &str) -> PathBuf {
        std::fs::create_dir_all(directory).unwrap();
        let path = directory.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn environment(path: &[&Path], omarchy: &[&Path]) -> LaunchEnvironment {
        LaunchEnvironment {
            path: Some(std::env::join_paths(path).unwrap()),
            terminal: None,
            omarchy: omarchy.iter().map(|path| path.to_path_buf()).collect(),
        }
    }

    #[test]
    fn the_configured_editor_wins_then_omarchy_then_settings() {
        let root = tempfile::tempdir().unwrap();
        let (bin, omarchy) = (root.path().join("bin"), root.path().join("omarchy"));
        let repository = Path::new("/work/東京 repo");

        let (command, opened) =
            editor_command("code", repository, &environment(&[&bin], &[])).unwrap();
        assert_eq!(opened, Opened::Configured);
        assert_eq!(command.get_program(), "code");
        assert_eq!(command.get_args().collect::<Vec<_>>(), [repository]);

        assert!(editor_command("", repository, &environment(&[&bin], &[&omarchy])).is_none());
        // Not executable, so not a launcher.
        std::fs::create_dir_all(&omarchy).unwrap();
        std::fs::write(omarchy.join("omarchy-launch-editor"), "").unwrap();
        assert!(editor_command("", repository, &environment(&[&bin], &[&omarchy])).is_none());

        // Omarchy's own directory, outside the PATH, leads the launcher's PATH.
        let launcher = program(&omarchy, "omarchy-launch-editor", "exit 0");
        let (command, opened) =
            editor_command("", repository, &environment(&[&bin], &[&omarchy])).unwrap();
        assert_eq!(opened, Opened::Omarchy);
        assert_eq!(command.get_program(), launcher.as_os_str());
        assert_eq!(command.get_args().collect::<Vec<_>>(), [repository]);
        assert_eq!(command.get_current_dir(), Some(repository));
        let path = command
            .get_envs()
            .find(|(name, _)| *name == "PATH")
            .and_then(|(_, value)| value)
            .unwrap();
        assert_eq!(
            std::env::split_paths(path).collect::<Vec<_>>(),
            [omarchy.clone(), bin.clone()]
        );

        // One on the PATH comes first.
        let on_path = program(&bin, "omarchy-launch-editor", "exit 0");
        let (command, _) =
            editor_command("", repository, &environment(&[&bin], &[&omarchy])).unwrap();
        assert_eq!(command.get_program(), on_path.as_os_str());
    }

    #[test]
    fn the_terminal_is_the_desktop_default_then_terminal_then_debian_alternative() {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        let repository = root.path().join("東京 repo");
        std::fs::create_dir(&repository).unwrap();

        let mut none = environment(&[&bin], &[]);
        let error = terminal_command(&repository, &none).unwrap_err();
        assert!(error.to_string().contains("xdg-terminal-exec"), "{error}");

        let alternative = program(&bin, "x-terminal-emulator", "exit 0");
        let command = terminal_command(&repository, &none).unwrap();
        assert_eq!(command.get_program(), alternative.as_os_str());
        assert_eq!(command.get_current_dir(), Some(repository.as_path()));

        none.terminal = Some("foot".into());
        assert_eq!(
            terminal_command(&repository, &none).unwrap().get_program(),
            "foot"
        );

        // The default terminal opens in the repository, by its argument and
        // its working directory.
        let record = root.path().join("record");
        let launcher = program(
            &bin,
            "xdg-terminal-exec",
            &format!(
                "printf '%s\\n%s\\n' \"$*\" \"$PWD\" > '{}'",
                record.display()
            ),
        );
        let command = terminal_command(&repository, &none).unwrap();
        assert_eq!(command.get_program(), launcher.as_os_str());
        launch(command, "spawn", "macOS").unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !record.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        // The argument is the path as given; the working directory is the
        // one the shell reads from the kernel, spelled without a link the
        // given path is reached through (a `TMPDIR` behind a link).
        let recorded = std::fs::read_to_string(&record).unwrap();
        let (argument, working) = recorded.split_once('\n').unwrap();
        assert_eq!(argument, format!("--dir={}", repository.display()));
        assert_eq!(
            Path::new(working.trim_end_matches('\n'))
                .canonicalize()
                .unwrap(),
            repository.canonicalize().unwrap(),
            "{recorded}"
        );
    }

    #[test]
    fn configured_terminal_and_file_editor_commands_reject_symlinks_and_avoid_shell_interpolation()
    {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        let repo = root.path().join("repo");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        let file = repo.join("src/main.rs");
        std::fs::write(&file, "fn main() {}\n").unwrap();
        let outside = root.path().join("secret.txt");
        std::fs::write(&outside, "secret\n").unwrap();
        symlink(&outside, repo.join("leaf-link.txt")).unwrap();
        symlink(root.path(), repo.join("dir-link")).unwrap();

        // safe_repo_file_path rejects empty, absolute, and traversal paths.
        assert!(safe_repo_file_path(&repo, Path::new("")).is_none());
        assert!(safe_repo_file_path(&repo, Path::new("/etc/passwd")).is_none());
        assert!(safe_repo_file_path(&repo, Path::new("../secret.txt")).is_none());
        assert_eq!(
            safe_repo_file_path(&repo, Path::new("src/main.rs")),
            Some(file.clone())
        );

        // verify_no_symlink_components accepts regular files and rejects leaf & ancestor symlinks and directories when regular file required.
        verify_no_symlink_components(&repo, &file, true).unwrap();
        assert!(verify_no_symlink_components(&repo, &repo.join("src"), true).is_err());
        verify_no_symlink_components(&repo, &repo.join("src"), false).unwrap();
        assert!(verify_no_symlink_components(&repo, &repo.join("leaf-link.txt"), true).is_err());
        assert!(
            verify_no_symlink_components(&repo, &repo.join("dir-link/secret.txt"), true).is_err()
        );

        // editor_working_dir never uses a file path as current_dir (prevents ENOTDIR).
        assert_eq!(editor_working_dir(&file), repo.join("src").as_path());
        assert_eq!(editor_working_dir(&repo), repo.as_path());

        // Configured terminal overrides xdg-terminal-exec.
        let _xdg = program(&bin, "xdg-terminal-exec", "exit 0");
        let env = environment(&[&bin], &[]);
        let term = terminal_command_with("ghostty", &repo, &env).unwrap();
        assert_eq!(term.get_program(), "ghostty");
        assert_eq!(term.get_current_dir(), Some(repo.as_path()));

        // Line-number flags per editor without shell interpolation.
        let expected_colon = format!("{}:42", file.display());
        let (code, opened) = file_editor_command("code", "", &repo, &file, Some(42), &env)
            .unwrap()
            .unwrap();
        assert_eq!(opened, Opened::Configured);
        assert_eq!(code.get_program(), "code");
        assert_eq!(
            code.get_args().collect::<Vec<_>>(),
            ["--goto", expected_colon.as_str()]
        );
        assert_eq!(code.get_current_dir(), Some(repo.as_path()));

        let (zed, _) = file_editor_command("zed", "", &repo, &file, Some(42), &env)
            .unwrap()
            .unwrap();
        assert_eq!(zed.get_program(), "zed");
        assert_eq!(
            zed.get_args().collect::<Vec<_>>(),
            ["--", expected_colon.as_str()]
        );

        let (idea, _) = file_editor_command("rustrover", "", &repo, &file, Some(42), &env)
            .unwrap()
            .unwrap();
        assert_eq!(idea.get_program(), "rustrover");
        assert_eq!(
            idea.get_args().collect::<Vec<_>>(),
            [
                std::ffi::OsStr::new("--line"),
                std::ffi::OsStr::new("42"),
                file.as_os_str(),
            ]
        );

        let (kate, _) = file_editor_command("kate", "", &repo, &file, Some(42), &env)
            .unwrap()
            .unwrap();
        assert_eq!(kate.get_program(), "kate");
        assert_eq!(
            kate.get_args().collect::<Vec<_>>(),
            [
                std::ffi::OsStr::new("-l"),
                std::ffi::OsStr::new("42"),
                std::ffi::OsStr::new("--"),
                file.as_os_str(),
            ]
        );

        // TUI editors (nvim and hx) wrap directly in the terminal with argv (no sh -c).
        let (nvim, _) = file_editor_command("nvim", "alacritty", &repo, &file, Some(42), &env)
            .unwrap()
            .unwrap();
        assert_eq!(nvim.get_program(), "alacritty");
        assert_eq!(
            nvim.get_args().collect::<Vec<_>>(),
            [
                std::ffi::OsStr::new("-e"),
                std::ffi::OsStr::new("nvim"),
                std::ffi::OsStr::new("+42"),
                std::ffi::OsStr::new("--"),
                file.as_os_str(),
            ]
        );

        let (hx, _) = file_editor_command("hx", "alacritty", &repo, &file, Some(42), &env)
            .unwrap()
            .unwrap();
        assert_eq!(hx.get_program(), "alacritty");
        assert_eq!(
            hx.get_args().collect::<Vec<_>>(),
            [
                std::ffi::OsStr::new("-e"),
                std::ffi::OsStr::new("hx"),
                std::ffi::OsStr::new("--"),
                std::ffi::OsStr::new(expected_colon.as_str()),
            ]
        );
    }
}

#[cfg(all(test, target_os = "linux"))]
mod main_menu_tests {
    use crate::command_palette::{COMMANDS, CommandId};
    use crate::*;
    use core::prelude::v1::test;

    thread_local! {
        /// How often the Main Menu's rows have been read
        /// (`PrimaryMenu::rows`).
        pub(super) static ROWS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    fn rows_read() -> usize {
        ROWS_READ.with(std::cell::Cell::get)
    }

    /// The label `id` reads in the palette and the Main Menu.
    fn label(id: CommandId) -> &'static str {
        COMMANDS
            .iter()
            .find(|spec| spec.id == id)
            .expect("the command is registered")
            .label
    }

    /// Where the open menu draws the item named `name`.
    fn item(cx: &mut VisualTestContext, name: &str) -> Option<Bounds<Pixels>> {
        cx.debug_bounds(format!("menu-item: {name} · MenuItem").leak())
    }

    /// Opens the Main Menu from its button.
    fn open(cx: &mut VisualTestContext) {
        crate::tags::tests::draw(cx);
        let trigger = cx.debug_bounds("main-menu").expect("the Main Menu button");
        cx.simulate_click(trigger.center(), Modifiers::default());
        crate::tags::tests::draw(cx);
    }

    /// The Linux Main Menu offers Browse stashes…, as the palette and the
    /// Working Changes Actions menu do, right after Compare revisions…
    /// among the repository's inspectors, before the separator above the
    /// editor and terminal handoff: in a repository with a stash, at 13 and
    /// 18 pt in a 461 × 490 window, choosing it opens Stashes with focus in
    /// its list. While a write runs, and through the reload after it, it
    /// waits as the Actions menu's item does: its reason is the palette's,
    /// the row states the write's label ("Fetching…", then
    /// "Refreshing…"), its name says when it is available, and a click
    /// opens nothing. The Main Menu had no way to Stashes.
    #[gpui::test]
    async fn the_main_menu_browses_stashes_as_the_palette_does(cx: &mut TestAppContext) {
        use crate::tags::tests::{draw, git, tagged_repository, window};
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        std::fs::write(repo.path().join("notes.txt"), "edited\n").unwrap();
        git(
            repo.path(),
            &[
                "stash",
                "push",
                "--include-untracked",
                "-m",
                "kept for later",
            ],
        );
        let (app, cx) = window(cx, &repo);
        cx.simulate_resize(size(px(461.), px(490.)));
        let (stashes, quick, compare, editor) = (
            label(CommandId::Stashes),
            label(CommandId::QuickOpen),
            label(CommandId::Compare),
            label(CommandId::Editor),
        );
        let slack = px(0.5);
        for text in [13, 18] {
            let at = format!("{text} pt in 461 × 490");
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            open(cx);
            let (Some(row), Some(first), Some(before), Some(after)) = (
                item(cx, stashes),
                item(cx, quick),
                item(cx, compare),
                item(cx, editor),
            ) else {
                panic!("{at}: the Main Menu draws {quick}, {compare}, {stashes} and {editor}");
            };
            // One row's pitch after Compare revisions…, as it follows Quick
            // Open; more than one before the editor, past the separator.
            let pitch = before.top() - first.top();
            assert!(
                (row.top() - before.top() - pitch).abs() <= slack
                    && after.top() - row.top() > pitch + slack,
                "{at}: {stashes} {row:?} follows {compare} {before:?} a row's pitch \
                 ({pitch:?}) apart, before the separator above {editor} {after:?}"
            );
            cx.simulate_click(row.center(), Modifiers::default());
            draw(cx);
            let (browser, list) = app
                .read_with(cx, crate::recovery::open_stash_list)
                .unwrap_or_else(|| panic!("{at}: choosing {stashes} opens Stashes"));
            crate::recovery::StashBrowser::lands(&browser, cx);
            assert!(
                cx.debug_bounds("saved-stash-row-0").is_some(),
                "{at}: Stashes shows the saved stash"
            );
            assert!(
                cx.update(|window, cx| window
                    .focused(cx)
                    .is_some_and(|focused| focused == list || focused.contains(&list, window))),
                "{at}: focus is in Stashes"
            );
            cx.simulate_keystrokes("escape");
            draw(cx);
            assert!(
                !cx.update(|window, cx| window.has_active_dialog(cx)),
                "{at}: Escape closes Stashes"
            );

            for (state, reason, wait) in [
                (
                    "during a write",
                    crate::workspace::BUSY_REASON,
                    "available when fetching finishes",
                ),
                (
                    "through the reload after a write",
                    crate::workspace::REFRESHING_ROWS_REASON,
                    "available when refreshing finishes",
                ),
            ] {
                app.update(cx, |app, _| {
                    if reason == crate::workspace::BUSY_REASON {
                        app.operation_busy = Some("Fetching…");
                    } else {
                        app.status_task = Some(Task::ready(()));
                        app.status_after_write = Some(app.work_generation);
                    }
                });
                assert_eq!(
                    cx.update(|window, cx| app.read(cx).menu_command_reason(
                        CommandId::Stashes,
                        window,
                        cx
                    )),
                    Some(reason),
                    "{at}: {state}, its reason is the palette's"
                );
                open(cx);
                let name = format!("{stashes}, {wait}");
                assert_eq!(
                    crate::native_accessibility::waiting_names::of(stashes).as_deref(),
                    Some(name.as_str()),
                    "{at}: {state}, the row is named for its wait"
                );
                let row = cx
                    .debug_bounds(format!("menu-item: {name} · MenuItem disabled").leak())
                    .unwrap_or_else(|| {
                        panic!("{at}: {state}, the row {name:?} is drawn unavailable")
                    });
                cx.simulate_click(row.center(), Modifiers::default());
                draw(cx);
                assert!(
                    cx.debug_bounds("saved-stash-row-0").is_none()
                        && !cx.update(|window, cx| window.has_active_dialog(cx)),
                    "{at}: {state}, a click on {row:?} opens no Stashes: {:?} {}",
                    cx.debug_bounds("saved-stash-row-0"),
                    cx.update(|window, cx| window.has_active_dialog(cx))
                );
                cx.simulate_keystrokes("escape");
                draw(cx);
                app.update(cx, |app, _| {
                    app.operation_busy = None;
                    app.status_task = None;
                    app.status_after_write = None;
                });
            }
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }

    /// The Main Menu belongs to the repository tab shown as it opened, as
    /// every menu belongs to its tab: a new tab opened while it is open, as
    /// Open…'s folder panel, which does not block the window, lets a person
    /// choose one, closes it, and the new tab takes focus where a new tab
    /// opened from the navigator with no menu open puts it, on its History
    /// list, which says its name, with nothing announced. The menu is opened
    /// while the navigator holds focus, which a closing menu would give back
    /// there: the list holds it because the new tab gave it there. The menu
    /// stayed open over the new tab, where its items did nothing: each acts
    /// only on the repository it opened for (`GitTurtle::run_menu_command`).
    #[gpui::test]
    async fn the_main_menu_closes_as_a_new_tab_opens(cx: &mut TestAppContext) {
        use crate::views::tests::{draw, history_window, settle};
        let (fixture, app, cx) = history_window(cx).await;
        for twin in ["first", "second"] {
            crate::tags::tests::git(fixture.path(), &["clone", "--quiet", "narrow", twin]);
        }
        let quick = label(CommandId::QuickOpen);
        let drawn = |cx: &mut VisualTestContext| {
            ["MenuItem", "MenuItem disabled"].iter().any(|role| {
                cx.debug_bounds(format!("menu-item: {quick} · {role}").leak())
                    .is_some()
            })
        };
        let (list, navigator) =
            app.read_with(cx, |app, _| (app.focus.clone(), app.nav_focus.clone()));
        cx.update(|window, cx| navigator.focus(window, cx));
        draw(cx);
        let open_tab = |name: &str, cx: &mut VisualTestContext| {
            let path = fixture.path().join(name);
            cx.update(|window, cx| {
                app.update(cx, |app, cx| app.open_repository_tab(path, window, cx))
            });
        };
        // Where a new tab opened from the navigator with no menu open puts
        // focus.
        open_tab("first", cx);
        settle(&app, cx).await;
        draw(cx);
        let unmenued = cx.update(|window, cx| window.focused(cx));
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
        settle(&app, cx).await;
        cx.update(|window, cx| navigator.focus(window, cx));
        draw(cx);
        let on_navigator = cx.update(|window, _| navigator.is_focused(window));
        open(cx);
        let opened = drawn(cx);
        let gives_back =
            app.read_with(cx, |app, cx| app.primary_menu.read(cx).return_focus.clone());
        let dismissed = crate::native_accessibility::tab_dismissals();
        crate::native_accessibility::written::forget();
        open_tab("second", cx);
        settle(&app, cx).await;
        draw(cx);
        draw(cx);
        let shown = app.read_with(cx, |app, _| app.repository_tabs.active);
        let menu = app.read_with(cx, |app, cx| app.primary_menu.read(cx).menu.is_some());
        let closed = !drawn(cx);
        let focus = cx.update(|window, cx| window.focused(cx));
        let named = crate::native_accessibility::written::get("history-pane")
            .and_then(|written| written.node.label().map(str::to_owned));
        let said: Vec<_> = crate::native_accessibility::written::announced_from("")
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert!(on_navigator, "the navigator holds focus");
        assert!(opened, "a click opens the Main Menu");
        assert!(
            gives_back == Some(navigator.clone()),
            "which would give focus back to the navigator"
        );
        assert_eq!(shown, Some(2), "the new tab shows");
        assert!(!menu && closed, "the Main Menu closes as the new tab shows");
        assert!(
            crate::native_accessibility::tab_dismissals() > dismissed,
            "closed by the tab change itself"
        );
        assert!(
            focus.is_some() && focus == unmenued && focus == Some(list),
            "the new tab takes focus where it does with no menu open, on its list"
        );
        assert!(
            focus != Some(navigator),
            "the closed menu gives none back to the navigator it was opened from"
        );
        assert_eq!(
            named.as_deref(),
            Some("Commit history"),
            "which says its name"
        );
        assert_eq!(said, Vec::<String>::new(), "nothing is announced");
    }

    /// The Main Menu, open as a write runs, builds its rows again as the
    /// write ends and as the reload after it lands, as the Actions menu
    /// follows writes: Browse stashes…, opened waiting for "Fetching…",
    /// waits for "Refreshing…" once the fetch has ended and is offered once
    /// the reload has landed, a click then opening Stashes, and Quick Open,
    /// refused by the fetch, is offered again with it; a notify that changes
    /// nothing the rows read reads none of them. Opened from F10 with the
    /// keyboard's cursor on Quick Open, the cursor stays there, and focus in
    /// the menu, through a fetch's start, its end and its reload's landing,
    /// so Enter opens Quick Open, and the closed menu follows nothing; with
    /// the cursor on Browse stashes…, a write that starts rests it there and
    /// says once why it waits. Built only as it opened, the menu went on
    /// saying "Fetching…" after the fetch, and read every row at each notify.
    #[gpui::test]
    async fn the_main_menu_follows_a_write_while_it_is_open(cx: &mut TestAppContext) {
        use crate::tags::tests::{draw, git, tagged_repository, window};
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        std::fs::write(repo.path().join("notes.txt"), "edited\n").unwrap();
        git(
            repo.path(),
            &["stash", "push", "--include-untracked", "-m", "kept"],
        );
        let (app, cx) = window(cx, &repo);
        let (stashes, quick) = (label(CommandId::Stashes), label(CommandId::QuickOpen));
        let waiting = |cx: &mut VisualTestContext, wait: &str| {
            cx.debug_bounds(
                format!("menu-item: {stashes}, available when {wait} finishes · MenuItem disabled")
                    .leak(),
            )
        };
        let refused = |cx: &mut VisualTestContext, name: &str| {
            cx.debug_bounds(format!("menu-item: {name} · MenuItem disabled").leak())
        };
        // A write runs, its reload yet to land, or neither.
        let write = |cx: &mut VisualTestContext, busy: Option<&'static str>, reload: bool| {
            app.update(cx, |app, cx| {
                app.operation_busy = busy;
                app.status_task = reload.then(|| Task::ready(()));
                app.status_after_write = reload.then_some(app.work_generation);
                cx.notify();
            });
            draw(cx);
        };

        write(cx, Some("Fetching…"), false);
        open(cx);
        assert!(
            waiting(cx, "fetching").is_some() && refused(cx, quick).is_some(),
            "opened during the fetch, {stashes} waits for it and {quick} is refused"
        );
        // A notify that changes nothing the rows read, as a fetch's progress
        // notices, reads no row; the fetch's end reads them again.
        let before = rows_read();
        app.update(cx, |_, cx| cx.notify());
        draw(cx);
        assert_eq!(
            rows_read(),
            before,
            "a notify that changes nothing the rows read reads none"
        );
        write(cx, None, true);
        assert!(rows_read() > before, "the fetch's end reads the rows again");
        assert!(
            waiting(cx, "fetching").is_none() && waiting(cx, "refreshing").is_some(),
            "once the fetch has ended, {stashes} waits for its reload: {:?} {:?}",
            waiting(cx, "fetching"),
            waiting(cx, "refreshing")
        );
        assert!(
            item(cx, quick).is_some(),
            "{quick}, which only the fetch refused, is offered"
        );
        write(cx, None, false);
        let row = item(cx, stashes)
            .unwrap_or_else(|| panic!("once the reload has landed, {stashes} is offered"));
        cx.simulate_click(row.center(), Modifiers::default());
        draw(cx);
        // Stashes reads its list on an executor of its own, which a draw
        // does not wait for: read before it landed, the row was missing
        // whenever the machine was loaded.
        let (browser, _) = app
            .read_with(cx, crate::recovery::open_stash_list)
            .expect("the menu built again opens Stashes");
        crate::recovery::StashBrowser::lands(&browser, cx);
        assert!(
            cx.update(|window, cx| window.has_active_dialog(cx))
                && cx.debug_bounds("saved-stash-row-0").is_some(),
            "the menu built again opens Stashes"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);

        // From the keyboard: Open, Projects, History, Changes, then Quick
        // Open, which the cursor keeps as the menu is built again, resting
        // there while the fetch refuses it, back on it as the fetch ends and
        // on it still as the reload lands, focus in the menu throughout;
        // Enter then opens Quick Open, and the closed menu follows nothing.
        cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
        let primary = app.read_with(cx, |app, _| app.primary_menu.clone());
        let in_menu = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                primary
                    .read(cx)
                    .menu
                    .as_ref()
                    .is_some_and(|menu| menu.focus_handle(cx).contains_focused(window, cx))
            })
        };
        cx.simulate_keystrokes("f10");
        draw(cx);
        for _ in 0..4 {
            cx.simulate_keystrokes("down");
        }
        draw(cx);
        for (busy, reload) in [(Some("Fetching…"), false), (None, true), (None, false)] {
            let before = rows_read();
            write(cx, busy, reload);
            assert!(
                rows_read() > before && in_menu(cx),
                "built again ({busy:?}, reload {reload}), focus stays in the menu"
            );
        }
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert!(
            cx.debug_bounds("quick-open-results").is_some(),
            "Enter on the row the cursor kept opens {quick}"
        );
        assert!(
            primary.read_with(cx, |menu, _| menu.menu.is_none() && menu._follows.is_none()),
            "the closed menu follows nothing"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);

        // From the keyboard: Open, Projects, History, Changes, Quick Open,
        // Compare revisions…, then Browse stashes….
        cx.simulate_keystrokes("f10");
        draw(cx);
        for _ in 0..6 {
            cx.simulate_keystrokes("down");
        }
        draw(cx);
        write(cx, Some("Fetching…"), false);
        let waits = format!("{stashes}, available when fetching finishes");
        assert_eq!(
            crate::copy_feedback::tests::announced(cx).map(|(_, said)| said),
            Some(waits.clone()),
            "the cursor resting on {stashes} says why it waits"
        );
        assert_eq!(
            crate::native_accessibility::menu_tests::cursor_among(cx, &[stashes, &waits]),
            [waits.as_str()],
            "the cursor stays drawn on {stashes} as it waits"
        );
        write(cx, None, false);
    }

    /// Opened with F10 while a fetch runs, the Main Menu's keys rest the
    /// keyboard's cursor on Browse stashes…, which waits for the fetch: Down
    /// reaches it from the first item, its row drawn as the cursor and
    /// named, as AT-SPI reports the selected item, "Browse stashes…,
    /// available when fetching finishes"; Enter there runs nothing and
    /// leaves the menu open with the cursor on it, the next Down moves on,
    /// Up comes back, and End and Home reach the last and first items the
    /// keys stop on. Passed over as every disabled item was, Down went from
    /// Compare revisions… to the editor, and Orca never spoke why Browse
    /// stashes… waited.
    #[gpui::test]
    async fn the_main_menu_keys_rest_on_browse_stashes_while_it_waits(cx: &mut TestAppContext) {
        use crate::native_accessibility::menu_tests::cursor_among;
        use crate::tags::tests::{draw, git, tagged_repository, window};
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        std::fs::write(repo.path().join("notes.txt"), "edited\n").unwrap();
        git(
            repo.path(),
            &["stash", "push", "--include-untracked", "-m", "kept"],
        );
        let (app, cx) = window(cx, &repo);
        cx.simulate_resize(size(px(461.), px(490.)));
        cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
        app.update(cx, |app, cx| {
            app.operation_busy = Some("Fetching…");
            cx.notify();
        });
        draw(cx);
        let stashes = label(CommandId::Stashes);
        let waits = format!("{stashes}, available when fetching finishes");
        // Every row by the name it is announced with.
        let names: Vec<&'static str> = super::PrimaryMenu::ORDER
            .iter()
            .flatten()
            .map(|id| match id {
                CommandId::Stashes => waits.clone().leak() as &str,
                id => label(*id),
            })
            .collect();
        let on = |cx: &mut VisualTestContext| {
            let on = cursor_among(cx, &names);
            assert!(on.len() <= 1, "one cursor: {on:?}");
            on.first().copied()
        };
        let primary = app.read_with(cx, |app, _| app.primary_menu.clone());
        let open =
            |cx: &mut VisualTestContext| primary.read_with(cx, |menu, _| menu.menu.is_some());

        cx.simulate_keystrokes("f10");
        draw(cx);
        let first = on(cx).expect("F10 opens on the first item that can act");
        assert_ne!(first, waits, "F10 opens on an item that can act");
        let mut walked = vec![first];
        for _ in 0..names.len() {
            cx.simulate_keystrokes("down");
            draw(cx);
            let at = on(cx).expect("Down keeps a cursor");
            if at == waits {
                break;
            }
            walked.push(at);
        }
        assert_eq!(
            on(cx),
            Some(waits.as_str()),
            "Down reaches {stashes} as it waits, after {walked:?}"
        );
        assert_eq!(
            crate::native_accessibility::waiting_names::of(stashes).as_deref(),
            Some(waits.as_str()),
            "the row the cursor rests on is named for its wait"
        );
        assert!(
            cx.debug_bounds(format!("menu-item: {waits} · MenuItem disabled").leak())
                .is_some(),
            "{waits:?} is announced unavailable"
        );

        cx.simulate_keystrokes("enter");
        draw(cx);
        assert!(
            !cx.update(|window, cx| window.has_active_dialog(cx))
                && cx.debug_bounds("saved-stash-row-0").is_none(),
            "Enter on the waiting {stashes} opens no Stashes"
        );
        assert!(open(cx), "the menu stays open");
        assert_eq!(on(cx), Some(waits.as_str()), "the cursor stays on it");

        cx.simulate_keystrokes("down");
        draw(cx);
        let next = on(cx).expect("Down keeps a cursor");
        assert_ne!(next, waits, "the next Down moves on");
        cx.simulate_keystrokes("up");
        draw(cx);
        assert_eq!(on(cx), Some(waits.as_str()), "Up comes back to it");
        cx.simulate_keystrokes("home");
        draw(cx);
        assert_eq!(on(cx), Some(first), "Home reaches the first item");
        cx.simulate_keystrokes("end");
        draw(cx);
        assert_eq!(
            on(cx),
            names.iter().rev().copied().find(|name| {
                cx.debug_bounds(format!("menu-item: {name} · MenuItem").leak())
                    .is_some()
            }),
            "End reaches the last item that can act"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
        app.update(cx, |app, cx| {
            app.operation_busy = None;
            cx.notify();
        });
        draw(cx);
    }
}

/// The menu bar's menus, as macOS draws them; built on Linux as well,
/// where nothing draws them, so these run on both.
#[cfg(test)]
mod menu_bar_tests {
    use crate::command_palette::CommandId;
    use crate::*;
    use core::prelude::v1::test;

    /// The View menu's items, by title, each with whether it was built
    /// refused.
    fn view_menu(cx: &mut VisualTestContext) -> Vec<(String, bool)> {
        cx.update(|_, cx| cx.get_menus())
            .unwrap_or_default()
            .into_iter()
            .find(|menu| menu.name.as_ref() == "View")
            .expect("the View menu")
            .items
            .into_iter()
            .filter_map(|item| match item {
                gpui::OwnedMenuItem::Action { name, disabled, .. } => Some((name, disabled)),
                _ => None,
            })
            .collect()
    }

    /// The menu bar's Browse Stashes… is refused as the shown tab's mark
    /// lands, for the palette's "Repository unavailable", and offered again
    /// as the mark clears: what the menus are built from ([`MenuState`])
    /// carries the mark. Without it a mark that landed built no menu, so
    /// View ▸ Browse Stashes… stayed offered on a marked tab, and a mark
    /// that cleared left it refused. A mark goes on and off here as it does
    /// without a read, so nothing else the menus read changes with it.
    #[gpui::test]
    async fn the_menu_bar_follows_the_shown_tab_s_mark(cx: &mut TestAppContext) {
        let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
        crate::views::tests::hold_quiet_reads_for_test(&app, cx);
        let refused = |cx: &mut VisualTestContext| {
            view_menu(cx)
                .into_iter()
                .find(|(name, _)| name.starts_with("Browse Stashes…"))
                .expect("the View menu offers Browse Stashes…")
                .1
        };
        let mark = |cx: &mut VisualTestContext, error: Option<&str>| {
            app.update(cx, |app, cx| {
                let index = app.repository_tabs.active.expect("a tab");
                app.repository_tabs.tabs[index].error = error.map(str::to_owned);
                cx.notify();
            });
            crate::tags::tests::draw(cx);
        };
        crate::tags::tests::draw(cx);
        assert!(!refused(cx), "offered at rest");
        mark(cx, Some("Repository unavailable"));
        assert_eq!(
            cx.update(|window, cx| {
                app.read(cx)
                    .menu_command_reason(CommandId::Stashes, window, cx)
            }),
            Some(crate::branch_actions::UNAVAILABLE_REASON),
            "the palette's reason"
        );
        assert!(refused(cx), "refused as the mark lands");
        mark(cx, None);
        assert!(!refused(cx), "offered again as it clears");
    }

    /// The menu bar's View menu offers Browse Stashes… right after Compare
    /// Revisions…, as the Linux Main Menu and the palette do, and choosing
    /// it opens Stashes with focus in its list. While a write runs, and
    /// through the reload after it, it is refused and its title states the
    /// write it waits for, "Browse Stashes… · Fetching…", then
    /// "· Refreshing…", the palette's reason refusing it; on another page
    /// it is refused with no wait; refused, choosing it opens nothing,
    /// though macOS may offer it. Once the write has landed it is offered
    /// again. The menu bar had no way to Stashes.
    #[gpui::test]
    async fn the_menu_bar_browses_stashes_as_the_main_menu_does(cx: &mut TestAppContext) {
        use crate::tags::tests::{draw, git, tagged_repository, window};
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        std::fs::write(repo.path().join("notes.txt"), "edited\n").unwrap();
        git(
            repo.path(),
            &["stash", "push", "--include-untracked", "-m", "kept"],
        );
        let (app, cx) = window(cx, &repo);
        const TITLE: &str = "Browse Stashes…";
        let stashes = |cx: &mut VisualTestContext| {
            let items = view_menu(cx);
            let at = items
                .iter()
                .position(|(name, _)| name.starts_with(TITLE))
                .unwrap_or_else(|| panic!("the View menu offers {TITLE}: {items:?}"));
            assert_eq!(
                items[at - 1].0,
                "Compare Revisions…",
                "{TITLE} follows Compare Revisions…: {items:?}"
            );
            items[at].clone()
        };
        let palette = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                app.read(cx)
                    .menu_command_reason(CommandId::Stashes, window, cx)
            })
        };
        // Chosen as macOS chooses it: dispatched where the window's focus
        // is, inside the app's view. Whether Stashes then shows.
        let opens = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                let focus = app.read(cx).app_focus.clone();
                if !focus.contains_focused(window, cx) {
                    focus.focus(window, cx);
                }
            });
            cx.dispatch_action(BrowseStashes);
            draw(cx);
            cx.update(|window, cx| window.has_active_dialog(cx))
                || cx.debug_bounds("saved-stash-row-0").is_some()
        };

        assert_eq!(stashes(cx), (TITLE.to_owned(), false), "offered at rest");
        assert!(opens(cx), "choosing it opens Stashes");
        let (browser, list) = app
            .read_with(cx, crate::recovery::open_stash_list)
            .expect("the open Stashes");
        crate::recovery::StashBrowser::lands(&browser, cx);
        assert!(
            cx.debug_bounds("saved-stash-row-0").is_some(),
            "Stashes shows the saved stash"
        );
        assert!(
            cx.update(|window, cx| window
                .focused(cx)
                .is_some_and(|focused| focused == list || focused.contains(&list, window))),
            "focus is in Stashes"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(
            !cx.update(|window, cx| window.has_active_dialog(cx))
                && cx.debug_bounds("saved-stash-row-0").is_none(),
            "Escape closes Stashes"
        );

        for (state, reason, title) in [
            (
                "during a write",
                crate::workspace::BUSY_REASON,
                format!("{TITLE} · Fetching…"),
            ),
            (
                "through the reload after a write",
                crate::workspace::REFRESHING_ROWS_REASON,
                format!("{TITLE} · Refreshing…"),
            ),
            (
                "on another page",
                "Return to the repository workspace first",
                TITLE.to_owned(),
            ),
        ] {
            app.update(cx, |app, cx| {
                match reason {
                    crate::workspace::BUSY_REASON => app.operation_busy = Some("Fetching…"),
                    crate::workspace::REFRESHING_ROWS_REASON => {
                        app.status_task = Some(Task::ready(()));
                        app.status_after_write = Some(app.work_generation);
                    }
                    _ => app.page = AppPage::Settings,
                }
                cx.notify();
            });
            draw(cx);
            assert_eq!(palette(cx), Some(reason), "{state}: the palette's reason");
            assert_eq!(stashes(cx), (title, true), "{state}: refused, saying why");
            assert!(!opens(cx), "{state}: choosing it opens nothing");
            app.update(cx, |app, cx| {
                app.operation_busy = None;
                app.status_task = None;
                app.status_after_write = None;
                app.page = AppPage::Repository;
                cx.notify();
            });
            draw(cx);
            assert_eq!(
                stashes(cx),
                (TITLE.to_owned(), false),
                "{state}: offered again once it ends"
            );
        }
    }
}

#[cfg(test)]
mod about_tests {
    use crate::*;
    use core::prelude::v1::test;

    /// Whether focus lies on About's Copy bug diagnostics, in its own key
    /// context ([`super::COPY_KEYS`]).
    fn on_copy(cx: &mut VisualTestContext) -> bool {
        cx.update(|window, _| {
            window
                .context_stack()
                .iter()
                .any(|context| format!("{context:?}").contains(super::COPY_KEYS))
        })
    }

    /// Return on About's Copy bug diagnostics copies the report once per
    /// press, under X11 too: the key's repeats (`REPEATS`) copy nothing
    /// more, About staying open with focus on the button, and after the
    /// key-up a new press copies again. Refused only when marked held, each
    /// X11 repeat, a fresh press there, copied the report again.
    #[gpui::test]
    async fn a_held_return_on_copy_bug_diagnostics_copies_once_per_press(cx: &mut TestAppContext) {
        use crate::branch_actions::tests::{REPEATS, enter};
        use crate::tags::tests::{draw, tagged_repository, window};
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        cx.update(|window, cx| app.update(cx, |app, cx| app.about(window, cx)));
        draw(cx);
        for _ in 0..8 {
            if on_copy(cx) {
                break;
            }
            cx.simulate_keystrokes("tab");
            draw(cx);
        }
        assert!(on_copy(cx), "Tab reaches Copy bug diagnostics");
        const UNTOUCHED: &str = "nothing copied";
        let reset = |cx: &mut VisualTestContext| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(UNTOUCHED.into()));
        };
        let copied = |cx: &mut VisualTestContext| {
            cx.read(|cx| cx.read_from_clipboard())
                .and_then(|item| item.text())
                .is_some_and(|text| text != UNTOUCHED)
        };
        for press in ["the first press", "a new press after the key-up"] {
            reset(cx);
            enter(cx, Some(false));
            draw(cx);
            assert!(copied(cx), "{press}: the report is copied");
            for (repeat, events) in REPEATS {
                reset(cx);
                for down in events {
                    enter(cx, *down);
                }
                draw(cx);
                assert!(!copied(cx), "{press}, {repeat}: nothing more is copied");
                assert!(
                    cx.update(|window, cx| window.has_active_dialog(cx)) && on_copy(cx),
                    "{press}, {repeat}: About stays open, focus on the button"
                );
            }
            enter(cx, None);
            draw(cx);
        }
    }

    #[gpui::test]
    async fn show_about_action_opens_about_dialog_and_macos_menu_exposes_it(
        cx: &mut TestAppContext,
    ) {
        use crate::tags::tests::{draw, tagged_repository, window};
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (_app, cx) = window(cx, &repo);
        cx.update(|_, cx| {
            let menus = cx.get_menus().expect("menu bar installed");
            let app_menu = menus
                .iter()
                .find(|menu| menu.name.as_ref() == "GitTurtle")
                .expect("GitTurtle application menu");
            assert!(
                matches!(
                    app_menu.items.first(),
                    Some(gpui::OwnedMenuItem::Action { name, .. }) if name == "About GitTurtle"
                ),
                "About GitTurtle must lead the application menu"
            );
        });
        cx.dispatch_action(ShowAbout);
        draw(cx);
        assert!(
            cx.update(|window, cx| window.has_active_dialog(cx)),
            "ShowAbout must open the About dialog"
        );
    }

    #[test]
    fn macos_terminal_command_handles_aliases_alacritty_kitty_and_defaults() {
        let repo = std::path::Path::new("/tmp/sample-repo");
        let args_of = |configured: &str| -> Vec<String> {
            macos_terminal_command(configured, repo)
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        assert_eq!(
            args_of(""),
            vec!["-a", "Terminal", "--", "/tmp/sample-repo"]
        );
        assert_eq!(
            args_of("iTerm2"),
            vec!["-a", "iTerm", "--", "/tmp/sample-repo"]
        );
        assert_eq!(
            args_of("Ghostty"),
            vec!["-a", "Ghostty", "--", "/tmp/sample-repo"]
        );
        assert_eq!(
            args_of("Alacritty"),
            vec![
                "-na",
                "Alacritty",
                "--args",
                "--working-directory",
                "/tmp/sample-repo"
            ]
        );
        assert_eq!(
            args_of("kitty"),
            vec!["-na", "kitty", "--args", "--directory", "/tmp/sample-repo"]
        );
    }

    #[test]
    fn recent_menu_labels_disambiguates_duplicates_and_strips_bidi() {
        let recents = vec![
            PathBuf::from("/work/alpha/app"),
            PathBuf::from("/personal/beta/app"),
            PathBuf::from("/work/unique\u{202e}repo"),
        ];
        let labels = recent_menu_labels(&recents, &HashMap::new());
        assert_eq!(labels, vec!["app — alpha", "app — beta", "uniquerepo"]);
    }
}
