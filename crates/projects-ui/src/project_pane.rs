use gitturtle_prefs::project_library::{LibraryRow, MAX_DEPTH, ProjectLibrary};
use gitturtle_ui::{
    a11y::LiveRegion as _,
    appearance,
    menu::{MenuWait, waiting_item},
    shortcuts,
};
use gpui_kit::component::{
    input::{Input, InputEvent, InputState},
    menu::{PopupMenu, PopupMenuItem},
};
use gpui_kit::*;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

pub trait ProjectPaneHost: 'static {
    fn open_group_form(&self, intent: GroupIntent, window: &mut Window, cx: &mut App);
    fn open_project_from_pane(&self, path: PathBuf, window: &mut Window, cx: &mut App);
    fn open_rename_project(&self, path: PathBuf, window: &mut Window, cx: &mut App);
    fn move_row(&self, key: RowKey, into: Option<u32>, window: &mut Window, cx: &mut App);
    fn remove_row(&self, key: RowKey, window: &mut Window, cx: &mut App);
    fn submit_group_name(
        &self,
        intent: GroupIntent,
        name: String,
        form: WeakEntity<GroupForm>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), String>;
}

/// What the group dialog will do when the user confirms it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GroupIntent {
    /// Create a group at the top level, or inside the given group.
    Create(Option<u32>),
    Rename(u32),
}

/// One visible line of the pane, ready to draw. Rows are rebuilt when the
/// library or a project name changes, not on every frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaneRow {
    Group {
        id: u32,
        name: String,
        depth: usize,
        collapsed: bool,
        projects: usize,
    },
    Project {
        /// Shared with the row's key and element ID, which each frame
        /// clones rather than copying the path.
        path: Arc<Path>,
        name: String,
        /// The parent folder, shown only when another project has the same
        /// display name, so two identically named checkouts stay apart.
        detail: Option<String>,
        location: String,
        depth: usize,
        parent: Option<u32>,
    },
}

impl PaneRow {
    pub fn depth(&self) -> usize {
        match self {
            Self::Group { depth, .. } | Self::Project { depth, .. } => *depth,
        }
    }

    pub fn key(&self) -> RowKey {
        match self {
            Self::Group { id, .. } => RowKey::Group(*id),
            Self::Project { path, .. } => RowKey::Project(path.clone()),
        }
    }
}

/// A stable identity for a row: the keyboard cursor follows it across list
/// changes, and the row menu acts on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowKey {
    Group(u32),
    /// The project's path, shared with its row ([`PaneRow::Project`]).
    Project(Arc<Path>),
}

impl RowKey {
    /// The row's element ID, from its group or project: the state GPUI keeps
    /// for the row, its open right-click and actions menus and its tooltip
    /// among it, stays with that group or project as rows come or go around
    /// it, and goes with the row when it leaves the list. Keyed by its place,
    /// a menu open on a project passed to the row that moved into that
    /// place, as a project added above it or a renamed one sorted elsewhere.
    /// It allocates nothing: a group's is its number beside a static name, a
    /// project's its row's shared path.
    pub fn element_id(&self) -> ElementId {
        match self {
            Self::Group(id) => ElementId::NamedInteger("project-group".into(), u64::from(*id)),
            Self::Project(path) => ElementId::Path(path.clone()),
        }
    }
}

/// One choice in a "Move to" menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    pub into: Option<u32>,
    pub label: String,
    /// The row already lives here.
    pub current: bool,
    /// A group cannot move inside itself, its own groups, or past the depth
    /// limit; those destinations stay visible but disabled.
    pub allowed: bool,
}

/// Groups first, then projects, each sorted by display name within its level.
/// The saved order still decides which ungrouped project a full list drops.
pub fn present_rows(library: &ProjectLibrary, name_of: impl Fn(&Path) -> String) -> Vec<PaneRow> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for path in library.projects() {
        *counts.entry(name_of(path)).or_default() += 1;
    }
    library
        .sorted_rows(&name_of)
        .into_iter()
        .map(|row| match row {
            LibraryRow::Group {
                id,
                name,
                depth,
                collapsed,
                projects,
            } => PaneRow::Group {
                id,
                name,
                depth,
                collapsed,
                projects,
            },
            LibraryRow::Project {
                path,
                depth,
                parent,
            } => {
                let name = name_of(&path);
                let detail =
                    (counts.get(&name).copied().unwrap_or(0) > 1).then(|| parent_label(&path));
                let location = path.display().to_string();
                PaneRow::Project {
                    path: path.into(),
                    name,
                    detail,
                    location,
                    depth,
                    parent,
                }
            }
        })
        .collect()
}

pub fn parent_label(path: &Path) -> String {
    let parent = path.parent();
    parent
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| parent.map(|p| p.display().to_string()).unwrap_or_default())
}

/// Why a project-list save failed, as the pane and the group dialog show it.
pub fn save_failure(error: &anyhow::Error) -> String {
    format!("Could not save the project list: {error:#}")
}

/// Every place a row can move to, in the pane's order. The current location
/// is marked, and impossible destinations are disabled instead of failing
/// after the click.
pub fn move_destinations(library: &ProjectLibrary, target: &RowKey) -> Vec<Destination> {
    let (current, moving_group, height) = match target {
        RowKey::Group(id) => (
            library.parent_of_group(*id).flatten(),
            Some(*id),
            library.group_height(*id).unwrap_or(1),
        ),
        RowKey::Project(path) => (library.parent_of_project(path), None, 0),
    };
    let mut destinations = vec![Destination {
        into: None,
        label: "Top level".into(),
        current: current.is_none(),
        allowed: true,
    }];
    for entry in library.sorted_groups() {
        if moving_group.is_some_and(|id| id == entry.id || library.group_contains(id, entry.id)) {
            continue;
        }
        // A group placed inside `entry` starts one level below it and brings
        // its own levels along; a project needs no room.
        let allowed = moving_group.is_none() || entry.depth + 1 + height <= MAX_DEPTH;
        destinations.push(Destination {
            into: Some(entry.id),
            label: library.group_path(entry.id).join(" › "),
            current: current == Some(entry.id),
            allowed,
        });
    }
    destinations
}

/// What the status bar says where Toggle Project List turns the pane on in a
/// window that cannot draw it beside the page's floor: nothing else on
/// screen changes, so the bar says why, feedback in place, in words short
/// enough to stay whole in a 461 px half tile at 18 pt, as the narrow
/// rail's "… unavailable: widen the window" does. "Project list hidden: the
/// window is too narrow to show it beside the page" ended in an ellipsis
/// there.
pub const HELD_BACK_NOTE: &str = "Project list hidden: widen the window";

/// What the status bar says where Toggle Project List turns the pane on from
/// the Projects hub, which never draws it, at any window width.
pub const HUB_ON_NOTE: &str = "Project list on: hidden on this page";

/// What the status bar says where Toggle Project List turns the pane off
/// while the window holds it back: nothing on screen changes there either.
pub const HELD_BACK_OFF_NOTE: &str = "Project list off";

/// What Settings' Show the project list switch says in its description's
/// place while it is on and the window holds the pane back, announced
/// politely as it is turned on there: the switch's row is where the person
/// looks, so the status line keeps the page's status.
pub const HELD_BACK_DESCRIPTION: &str = "Hidden: widen the window to show the list beside the page";

/// What a row menu shows, captured when the menu opens or is built again.
/// Pointer menus read it from the entity at that moment; the keyboard menu
/// captures it before building, because the entity is being updated then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuSnapshot {
    pub name: String,
    /// Why a running write refuses Open project, which it then states.
    pub busy: Option<MenuWait>,
    pub destinations: Vec<Destination>,
}

/// One menu for the hover button, the right-click and Shift-F10. Nothing is
/// rebuilt while rows render; the snapshot arrives when the menu opens, and
/// again as a write starts or ends, which builds each of them again
/// (`native_accessibility::MenuInputs`).
pub fn row_menu(
    menu: PopupMenu,
    owner: &Rc<dyn ProjectPaneHost>,
    key: &RowKey,
    snapshot: Option<MenuSnapshot>,
) -> PopupMenu {
    let Some(snapshot) = snapshot else {
        return menu.item(PopupMenuItem::new("Unavailable").disabled(true));
    };
    let MenuSnapshot {
        name,
        busy,
        destinations,
    } = snapshot;
    let mut menu = match key {
        RowKey::Group(id) => {
            let id = *id;
            let rename = owner.clone();
            let nest = owner.clone();
            menu.label(name)
                .item(
                    PopupMenuItem::new("Rename group…").on_click(move |_, window, cx| {
                        rename.open_group_form(GroupIntent::Rename(id), window, cx);
                    }),
                )
                .item(
                    PopupMenuItem::new("New group inside…").on_click(move |_, window, cx| {
                        nest.open_group_form(GroupIntent::Create(Some(id)), window, cx);
                    }),
                )
        }
        RowKey::Project(path) => {
            let open = owner.clone();
            let open_path = path.clone();
            let rename = owner.clone();
            let rename_path = path.clone();
            menu.label(name)
                .item(
                    waiting_item("Open project", false, busy).on_click(move |_, window, cx| {
                        let target = open_path.to_path_buf();
                        open.open_project_from_pane(target, window, cx);
                    }),
                )
                .item(
                    PopupMenuItem::new("Rename project…").on_click(move |_, window, cx| {
                        let target = rename_path.to_path_buf();
                        rename.open_rename_project(target, window, cx);
                    }),
                )
        }
    };
    menu = menu.separator().label("Move to");
    for destination in destinations {
        let owner = owner.clone();
        let key = key.clone();
        let into = destination.into;
        menu = menu.item(
            PopupMenuItem::new(destination.label)
                .checked(destination.current)
                .disabled(!destination.allowed || destination.current)
                .on_click(move |_, window, cx| {
                    let key = key.clone();
                    owner.move_row(key, into, window, cx);
                }),
        );
    }
    let remove = owner.clone();
    let key = key.clone();
    menu.separator().item(
        PopupMenuItem::new(match &key {
            RowKey::Group(_) => "Remove group, keep its projects",
            RowKey::Project(_) => "Remove from the project list",
        })
        .on_click(move |_, window, cx| {
            let key = key.clone();
            remove.remove_row(key, window, cx);
        }),
    )
}

/// Naming a group changes application data only, so this form validates text
/// and keeps what the user typed when a save fails.
pub struct GroupForm {
    owner: Rc<dyn ProjectPaneHost>,
    intent: GroupIntent,
    pub parent: Option<String>,
    pub input: Entity<InputState>,
    pub error: Option<String>,
    /// How many refusals the form has given, each on a fresh error node that
    /// assistive technology announces, as Rename project's are: the line
    /// kept one node, so a name refused again was heard as nothing.
    pub errors_shown: usize,
    pub pending: bool,
    pub visible: bool,
    _subscription: Subscription,
}

impl GroupForm {
    pub fn new(
        owner: Rc<dyn ProjectPaneHost>,
        intent: GroupIntent,
        current: Option<String>,
        parent: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            let state = InputState::new(window, cx).placeholder("Work");
            match &current {
                Some(name) => state.default_value(name.clone()),
                None => state,
            }
        });
        // Return submits through the dialog's default action alone, which
        // runs once per press, as the key goes down, never on a held key's
        // repeats, under X11 too, and never for a modified Enter. The field's
        // own `PressEnter`, which the field sends for every Enter key-down,
        // submitted the form as well, so after a refused save each repeat
        // began another write, and an empty name's refusal was given twice
        // per press, as Rename project's was.
        let subscription = cx.subscribe_in(&input, window, |this, _, event, _, cx| {
            if let InputEvent::Change = event {
                this.error = None;
                cx.notify();
            }
        });
        Self {
            owner,
            intent,
            parent,
            input,
            error: None,
            errors_shown: 0,
            pending: false,
            visible: true,
            _subscription: subscription,
        }
    }

    /// Shows `error` on a fresh node, announced at once, however often the
    /// same reason is given.
    pub fn refuse(&mut self, error: String) {
        self.errors_shown = self.errors_shown.wrapping_add(1);
        self.error = Some(error);
    }

    /// Keep the reviewed target and text until persistence reports success.
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending || !self.visible {
            return;
        }
        let name = self.input.read(cx).value().trim().to_owned();
        if name.is_empty() {
            self.refuse("Enter a name for this group.".into());
            cx.notify();
            return;
        }
        self.pending = true;
        self.error = None;
        let intent = self.intent;
        let form = cx.entity().downgrade();
        // The owner answers a refusal here rather than updating this form,
        // which is being updated while it asks.
        let refusal = self
            .owner
            .submit_group_name(intent, name, form, window, cx)
            .err();
        if let Some(refusal) = refusal {
            self.pending = false;
            self.refuse(refusal);
        }
        cx.notify();
    }
}

impl Render for GroupForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = appearance::palette(cx);
        let description = match (self.intent, &self.parent) {
            (GroupIntent::Rename(_), _) => {
                "Groups only organize this list. Nothing on disk changes.".to_owned()
            }
            (GroupIntent::Create(None), _) => {
                "A group at the top level of your project list. Nothing on disk changes.".to_owned()
            }
            (GroupIntent::Create(Some(_)), Some(parent)) => {
                format!("A group inside {parent}. Nothing on disk changes.")
            }
            (GroupIntent::Create(Some(_)), None) => {
                "A group inside the group you chose. Nothing on disk changes.".to_owned()
            }
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .id("project-group-description")
                    .text_size(appearance::ui_text(12.))
                    .line_height(relative(1.5))
                    .text_color(rgb(colors.muted))
                    .child(description),
            )
            .child(
                div()
                    .id("project-group-label")
                    .text_size(appearance::ui_text(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .child("Group name"),
            )
            .child(
                Input::new(&self.input)
                    .aria_label("Group name")
                    .disabled(self.pending),
            )
            .children(self.error.as_ref().map(|error| {
                div()
                    // A fresh node for each refusal, heard again however
                    // often the same one is given.
                    .id(("project-group-error", self.errors_shown))
                    .alert(error.clone())
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(colors.removed))
                    .p_2()
                    .text_size(appearance::ui_text(12.))
                    .text_color(rgb(colors.removed))
                    .child(error.clone())
            }))
    }
}

pub fn project_tree_label() -> String {
    let enter = shortcuts::ENTER;
    format!(
        "Projects. Arrow keys browse; Left and Right collapse or expand a group; {enter} opens a project; Shift F10 opens project or group actions"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn folder_name(path: &Path) -> String {
        path.file_name()
            .expect("folder name")
            .to_string_lossy()
            .into_owned()
    }

    fn library_with_group() -> (ProjectLibrary, u32, Vec<PathBuf>) {
        let paths: Vec<PathBuf> = ["alpha", "beta"]
            .iter()
            .map(|name| Path::new("/projects").join(name))
            .collect();
        let mut library = ProjectLibrary::default();
        for path in &paths {
            library.remember(path);
        }
        let group = library.create_group(None, "Work").unwrap();
        library.move_project(&paths[0], Some(group)).unwrap();
        (library, group, paths)
    }

    #[test]
    fn rows_sort_each_level_by_name_and_tell_identically_named_projects_apart() {
        let mut library = ProjectLibrary::default();
        for path in ["/work/api", "/home/api", "/work/Zebra", "/work/beta"] {
            assert!(library.remember(Path::new(path)));
        }
        let tools = library.create_group(None, "tools").unwrap();
        let archive = library.create_group(None, "Archive").unwrap();
        library
            .move_project(Path::new("/home/api"), Some(tools))
            .unwrap();
        let rows = present_rows(&library, folder_name);
        let summary: Vec<String> = rows
            .iter()
            .map(|row| match row {
                PaneRow::Group { name, depth, .. } => format!("{depth}:{name}/"),
                PaneRow::Project {
                    name,
                    detail,
                    depth,
                    ..
                } => format!(
                    "{depth}:{name}{}",
                    detail
                        .as_ref()
                        .map(|detail| format!(" ({detail})"))
                        .unwrap_or_default()
                ),
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                "0:Archive/",
                "0:tools/",
                "1:api (home)",
                "0:api (work)",
                "0:beta",
                "0:Zebra",
            ]
        );
        // A chosen name that differs removes the ambiguity, so the folder goes.
        let rows = present_rows(&library, |path| {
            if path == Path::new("/home/api") {
                "Home API".into()
            } else {
                folder_name(path)
            }
        });
        assert!(rows.iter().all(|row| !matches!(
            row,
            PaneRow::Project {
                detail: Some(_),
                ..
            }
        )));
        let _ = archive;
    }

    #[test]
    fn move_destinations_exclude_impossible_targets_and_mark_the_current_place() {
        let mut library = ProjectLibrary::default();
        let work = library.create_group(None, "Work").unwrap();
        let clients = library.create_group(Some(work), "Clients").unwrap();
        let deep = library.create_group(Some(clients), "Deep").unwrap();
        let other = library.create_group(None, "Other").unwrap();
        let project = Path::new("/projects/alpha");
        library.remember(project);
        library.move_project(project, Some(clients)).unwrap();

        let labels = |destinations: &[Destination]| {
            destinations
                .iter()
                .map(|d| {
                    format!(
                        "{}{}{}",
                        d.label,
                        if d.current { " ✓" } else { "" },
                        if d.allowed { "" } else { " ✗" }
                    )
                })
                .collect::<Vec<_>>()
        };
        // A group never sees itself or its own groups; its parent is marked.
        assert_eq!(
            labels(&move_destinations(&library, &RowKey::Group(clients))),
            vec!["Top level", "Other", "Work ✓"]
        );
        assert_eq!(
            labels(&move_destinations(&library, &RowKey::Group(work))),
            vec!["Top level ✓", "Other"]
        );
        // Work is three levels tall, so it fits under a top-level group or its
        // child, but a third level down would push Deep past the limit.
        let mut tall = library.clone();
        let sub = tall.create_group(Some(other), "Sub").unwrap();
        let deeper = tall.create_group(Some(sub), "Deeper").unwrap();
        assert_eq!(
            labels(&move_destinations(&tall, &RowKey::Group(work))),
            vec![
                "Top level ✓",
                "Other",
                "Other › Sub",
                "Other › Sub › Deeper ✗",
            ]
        );
        // A single-level group still fits anywhere the limit allows.
        assert_eq!(
            labels(&move_destinations(&tall, &RowKey::Group(deep))),
            vec![
                "Top level",
                "Other",
                "Other › Sub",
                "Other › Sub › Deeper",
                "Work",
                "Work › Clients ✓",
            ]
        );
        let _ = deeper;
        // A project can go anywhere; its current group is marked.
        assert_eq!(
            labels(&move_destinations(
                &library,
                &RowKey::Project(project.into())
            )),
            vec![
                "Top level",
                "Other",
                "Work",
                "Work › Clients ✓",
                "Work › Clients › Deep"
            ]
        );
    }

    /// A project row's key and element ID share the row's path rather than
    /// copying it, so drawing the row allocates nothing for either: the ID
    /// once copied the path into a new allocation in every frame.
    #[test]
    fn a_project_rows_key_and_id_share_its_path() {
        let (library, _, _) = library_with_group();
        let rows = present_rows(&library, folder_name);
        let (row, path) = rows
            .iter()
            .find_map(|row| match row {
                PaneRow::Project { path, .. } => Some((row, path)),
                PaneRow::Group { .. } => None,
            })
            .expect("a project row");
        let key = row.key();
        assert!(
            matches!(&key, RowKey::Project(shared) if std::sync::Arc::ptr_eq(shared, path)),
            "the key shares the row's path"
        );
        assert!(
            matches!(key.element_id(), ElementId::Path(shared) if std::sync::Arc::ptr_eq(&shared, path)),
            "the element ID shares it too"
        );
    }

    #[test]
    fn project_tree_label_uses_platform_enter_key_name() {
        let enter = shortcuts::ENTER;
        let label = project_tree_label();
        assert!(
            label.contains(&format!("{enter} opens a project;")),
            "{label}"
        );
        if cfg!(target_os = "macos") {
            assert!(!label.contains("Enter"), "{label}");
        }
    }
}
