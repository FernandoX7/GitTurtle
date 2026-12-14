//! Native named-profile picker. Definitions are app preferences; applying one is
//! a separate, captured Git operation with a visible configuration-scope review.
use crate::*;
use gitturtle_core::{ProfilePlan, WriteCommand};
pub use gitturtle_projects_ui::profiles::{
    LOADING_PROFILES, Manager, MenuGroup, PROFILE_ICON, PROFILES_SAVED, ProfileForm, ProfileLabel,
    ProfilesHost, REPOSITORY_UNAVAILABLE, ROW_CONTROL, Refusal, SAVING_PROFILE,
    STORAGE_UNAVAILABLE, current_identity,
};
#[cfg(test)]
pub(crate) use gitturtle_projects_ui::profiles::{
    PROFILE_LABELS_BUILT, PROFILE_PICKER_DRAWN, PROFILE_PICKER_TEXT_FORMATTED, forget_picker_text,
};
use gitturtle_projects_ui::profiles::{PROFILE_MATCHES, PROFILE_TITLES, PROFILE_TOOLTIPS};
use gpui_kit::{
    component::{
        WindowExt,
        menu::{PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder,
};
#[cfg(test)]
mod manager_tests;
#[cfg(test)]
mod menu_tests;
use crate::focus_reveal::{FocusReveal, Trigger};
use crate::native_accessibility::{MenuReasons, text as label};
pub(crate) use gitturtle_prefs::profiles as store;
use store::{Definition, Mutation, Store};

struct AppProfilesHost(WeakEntity<GitTurtle>);

impl ProfilesHost for AppProfilesHost {
    fn open_profile_editor(&self, previous: Option<Definition>, window: &mut Window, cx: &mut App) {
        let _ = self
            .0
            .update(cx, |this, cx| this.edit_profile(previous, window, cx));
    }

    fn prepare_profile(
        &self,
        definition: Definition,
        path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _ = self.0.update(cx, |this, cx| {
            if this.path == path {
                this.prepare_profile(definition, window, cx);
            }
        });
    }

    fn delete_profile(&self, definition: Definition, window: &mut Window, cx: &mut App) {
        let _ = self
            .0
            .update(cx, |this, cx| this.delete_profile(definition, window, cx));
    }

    fn submit_profile_mutation(
        &self,
        mutation: Mutation,
        form: WeakEntity<ProfileForm>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        self.0
            .update(cx, |this, cx| {
                if this.operation_busy.is_some() || this.profiles.saving {
                    return false;
                }
                this.save_profile_mutation(mutation, Some(form), window, cx);
                true
            })
            .unwrap_or(false)
    }
}

/// Presses a profile's Apply…, whose review opens once its preparation
/// answers, for the regression of the reads a preparation's end runs in
/// `page_navigation::tests`.
#[cfg(test)]
pub(crate) fn apply_profile(app: &mut GitTurtle, window: &mut Window, cx: &mut Context<GitTurtle>) {
    let definition = Definition {
        id: "reviewer".into(),
        label: "Reviewer".into(),
        name: "Reviewer".into(),
        email: "reviewer@example.com".into(),
        signing: None,
    };
    app.prepare_profile(definition, window, cx);
}

#[derive(Default)]
pub(super) struct State {
    store: Option<Store>,
    error: Option<String>,
    saving: bool,
    failed: Option<Mutation>,
    draft: Option<Entity<ProfileForm>>,
    pub prepared: Option<Definition>,
    /// The body of the profiles dialog opened last, for tests.
    #[cfg(test)]
    manager: Option<FocusReveal>,
}

#[cfg(test)]
thread_local! {
    /// The commands of the profile menu as last built, for a test.
    static PROFILE_MENU_ITEMS: std::cell::RefCell<Vec<crate::branch_actions::PickerItem>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Adds `item` to the profile menu, noting in a test build what it says and
/// whether it is refused with a reason ([`PROFILE_MENU_ITEMS`]).
fn profile_menu_item(menu: PopupMenu, item: PopupMenuItem) -> PopupMenu {
    #[cfg(test)]
    if let Some(noted) = crate::branch_actions::PickerItem::of(&item) {
        PROFILE_MENU_ITEMS.with(|items| items.borrow_mut().push(noted));
    }
    menu.item(item)
}

impl GitTurtle {
    pub(super) fn profile_save_pending(&self) -> bool {
        self.profiles.saving
    }

    /// Why `group`'s items are refused for the window's own state rather
    /// than a write's, the first reason that holds, or `None` while none
    /// does: what the menu's rows state and what its key compares
    /// ([`Self::profile_menu_refusal`]), so the open menu is built again
    /// whenever a row's reason changes. A reason of the item's own comes
    /// first, as no wait's end would make it available, then a profile
    /// save, which refuses every item that acts, then the read the item
    /// waits for: the saved profiles' first read for New profile…, the
    /// repository's for a saved profile. The saved profiles are listed only
    /// once read, so until then their group states that read's reason. The
    /// menu's key once ranked the save first and its rows a reason of the
    /// item's own first, so a read that failed during a save left the open
    /// menu stating the save, and one that succeeded left it without the
    /// saved profiles, until the save ended.
    fn profile_menu_reason(&self, group: MenuGroup) -> Option<Refusal> {
        let saving = self
            .profiles
            .saving
            .then_some(Refusal::Waits(SAVING_PROFILE));
        let store = match (&self.profiles.store, &self.profiles.error) {
            (Some(_), _) => None,
            (None, None) => Some(Refusal::Waits(LOADING_PROFILES)),
            (None, Some(_)) => Some(Refusal::Own(STORAGE_UNAVAILABLE)),
        };
        match group {
            // A marked tab's repository is the one read before the mark:
            // Apply's review named its configuration, and Git core refused
            // the write it then confirmed (probe Q3).
            MenuGroup::Saved => store.or(match (self.repository.is_none(), self.loading) {
                (false, _) if self.shown_tab_unavailable() => {
                    Some(Refusal::Own(REPOSITORY_UNAVAILABLE))
                }
                (false, _) => saving,
                (true, Some(read)) => saving.or(Some(Refusal::Waits(read))),
                (true, None) => Some(Refusal::Own(REPOSITORY_UNAVAILABLE)),
            }),
            MenuGroup::Create => match store {
                own @ Some(Refusal::Own(_)) => own,
                read => saving.or(read),
            },
            // Refused on a marked tab, as the palette's Manage Git
            // profiles… is: the manager's Apply… names the repository read
            // before the mark (decided 2026-11-11: an entry is offered only
            // where it can act, as the palette's other repository entries
            // are there). It was offered, the manager opening with Apply…
            // refused in the mark's words.
            MenuGroup::Manage => saving.or_else(|| {
                (self.repository.is_some() && self.shown_tab_unavailable())
                    .then_some(Refusal::Own(REPOSITORY_UNAVAILABLE))
            }),
        }
    }

    /// Why Retry profile storage is offered, below the line that says what
    /// failed: the saved profiles' last read or save failed; `None` while
    /// neither did. The menu's key reads it as Retry's group
    /// ([`Self::profile_menu_refusal`]), so the open menu offers Retry as a
    /// failure comes and takes it away as one ends. Read only for why items
    /// were refused, which a failure changes nowhere once the saved
    /// profiles are listed, a menu open as a later read or save failed went
    /// without Retry, and one open as a read then succeeded kept it, until
    /// the menu was opened again.
    fn profile_store_failure(&self) -> Option<&'static str> {
        self.profiles.error.is_some().then_some(STORAGE_UNAVAILABLE)
    }

    /// Each group's reason by the text it states
    /// (`AppDropdown::follows_refusal`, which builds the open menu again
    /// when any changes): every reason a row states for the window's own
    /// state, so the menu is built again whenever one changes, and why
    /// Retry profile storage is offered. A write's is followed apart
    /// (`AppDropdown::follows_writes`).
    fn profile_menu_refusal(&self) -> MenuReasons {
        let [saved, create, manage] =
            MenuGroup::ALL.map(|group| self.profile_menu_reason(group).map(Refusal::text));
        [saved, create, manage, self.profile_store_failure()]
    }
    /// The profile store failed with `error`, for tests in other modules.
    #[cfg(test)]
    pub(crate) fn fail_profile_store(&mut self, error: &str) {
        self.profiles.error = Some(error.into());
    }
    pub(super) fn load_profiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let response = self.preferences_writer.submit_read(Store::load);
        cx.spawn_in(window, async move |this, cx| {
            let result = response
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Profile loading was interrupted")));
            let _ = this.update_in(cx, |this, _, cx| {
                match result {
                    Ok(store) => {
                        this.profiles.store = Some(store);
                        this.profiles.error = None;
                    }
                    Err(error) => this.profiles.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }
    /// The header picker's label: the assigned profile, marked where it
    /// differs from the effective identity, or the effective author's name.
    pub(super) fn profile_title(&self) -> String {
        self.profile_label().text()
    }

    /// What [`Self::profile_title`] is made of, borrowed, so the header
    /// compares it each frame without formatting the label: the assigned
    /// profile's label and whether the effective identity differs from it,
    /// or else the effective author's name, if any. Whether it differs is
    /// decided again only when the assigned profile or the effective
    /// identity changes ([`PROFILE_MATCHES`]): its comparison clones the
    /// profile's identity.
    pub(super) fn profile_label(&self) -> ProfileLabel<'_> {
        let assignment = self
            .path
            .as_ref()
            .and_then(|path| self.profiles.store.as_ref()?.assigned(path));
        match (assignment, self.shown_profile()) {
            (Some(saved), effective) => ProfileLabel::Assigned {
                label: Cow::Borrowed(&saved.label),
                differs: effective.is_some_and(|effective| {
                    !PROFILE_MATCHES.with_borrow_mut(|matches| {
                        *matches.get_where(
                            |(kept, against)| kept == saved && against == effective,
                            || (saved.clone(), effective.clone()),
                            |(saved, effective)| saved.identity().matches(effective),
                        )
                    })
                }),
            },
            (None, Some(effective)) if !effective.name.is_empty() => {
                ProfileLabel::Effective(Cow::Borrowed(&effective.name))
            }
            (None, _) => ProfileLabel::None,
        }
    }

    /// The effective identity the header speaks from: none on a marked
    /// tab, whose identity is the last one read, from the configuration of
    /// a repository the tab can no longer open, so the picker names no
    /// author and its tooltip no address from before, and an assigned
    /// profile no difference from it.
    fn shown_profile(&self) -> Option<&gitturtle_core::GitProfile> {
        self.profile
            .as_ref()
            .filter(|_| !self.shown_tab_unavailable())
    }

    /// [`Self::profile_title`] as the picker draws it, and the picker's
    /// accessible name, which reads it, formatted again only when what it is
    /// made of changes ([`PROFILE_TITLES`]).
    fn shown_profile_title(&self) -> (SharedString, SharedString) {
        let label = self.profile_label();
        PROFILE_TITLES.with_borrow_mut(|titles| {
            titles
                .get_where(
                    |kept| *kept == label,
                    || label.owned(),
                    |label| {
                        let title: SharedString = label.clone().text().into();
                        #[cfg(test)]
                        PROFILE_PICKER_TEXT_FORMATTED.with(|formatted| {
                            formatted.set(formatted.get() + 1);
                        });
                        let name = format!("Git profile: {title}. Choose or manage profiles");
                        (title, name.into())
                    },
                )
                .clone()
        })
    }

    /// The picker's tooltip: the effective identity with where its
    /// configuration lives, or what the picker offers without one, formatted
    /// again only when that identity changes ([`PROFILE_TOOLTIPS`]); the
    /// picker formatted it on every frame.
    fn shown_profile_tooltip(&self) -> SharedString {
        let identity = self
            .shown_profile()
            .map(|p| (p.name.as_str(), p.email.as_str(), p.private_worktree));
        PROFILE_TOOLTIPS.with_borrow_mut(|tooltips| {
            tooltips
                .get_where(
                    |kept| {
                        kept.as_ref()
                            .map(|(name, email, private)| (name.as_str(), email.as_str(), *private))
                            == identity
                    },
                    || {
                        identity.map(|(name, email, private)| {
                            (name.to_owned(), email.to_owned(), private)
                        })
                    },
                    |identity| {
                        #[cfg(test)]
                        PROFILE_PICKER_TEXT_FORMATTED.with(|formatted| {
                            formatted.set(formatted.get() + 1);
                        });
                        identity.as_ref().map_or_else(
                            || {
                                SharedString::new_static(
                                    "Choose or manage named Git author profiles",
                                )
                            },
                            |(name, email, private)| {
                                format!(
                                    "{name} <{email}> · {}",
                                    if *private {
                                        "Private worktree configuration"
                                    } else {
                                        "Repository configuration shared by linked worktrees"
                                    }
                                )
                                .into()
                            },
                        )
                    },
                )
                .clone()
        })
    }

    /// The picker, [`ROW_CONTROL`] px tall at the default interface size, as
    /// the header's other controls are; `compact` draws only the icon, in a
    /// square of that size. In the compact header's `row` it takes its
    /// neighbours' transparent frame and scaled icon; in the full header it
    /// is the secondary picker.
    pub(super) fn render_profile_button(
        &self,
        compact: bool,
        row: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (title, name) = self.shown_profile_title();
        let tooltip = self.shown_profile_tooltip();
        #[cfg(test)]
        PROFILE_PICKER_DRAWN.with(|drawn| {
            *drawn.borrow_mut() = Some((name.clone(), tooltip.clone()));
        });
        let owner = cx.entity().downgrade();
        let size = ROW_CONTROL;
        crate::views::note_control_icon(&"profile".into(), PROFILE_ICON);
        Button::new("profile")
            .debug_selector(|| "profile-button".into())
            .map(|button| {
                if row {
                    button
                        .with_variant(crate::appearance::control_button_variant(false))
                        .px(crate::appearance::ui_size(6.))
                        .rounded(crate::appearance::ui_size(7.))
                } else {
                    button.secondary()
                }
            })
            .h(crate::appearance::ui_size(size))
            .max_w(px(230.))
            // The kit sizes a label-less button as a square icon button; the
            // caret and the full button's padding would clip the icon.
            .map(|button| {
                if compact {
                    button.w(crate::appearance::ui_size(size))
                } else {
                    button.px_3().label(title.clone())
                }
            })
            .icon(Icon::default().path(PROFILE_ICON).size(if row {
                crate::appearance::ui_size(16.)
            } else {
                px(16.)
            }))
            .dropdown_caret(!compact)
            // Its menu opens until a write looks busy, offering none of the
            // items the write refuses; only then does the picker look
            // unavailable (`workspace::BusyLook`). It dimmed the moment any
            // write started. A profile save in progress leaves it so at once.
            .map(|picker| {
                crate::workspace::refusing(
                    picker,
                    || "profile-button".into(),
                    false,
                    self.operation_shown().is_some() || self.profiles.saving,
                )
            })
            .accessibility_label(name)
            .tooltip(tooltip)
            .app_menu_within(px(440.), move |mut menu, _, cx| {
                let Some(view) = owner.upgrade() else {
                    return menu;
                };
                let this = view.read(cx);
                let path = this.path.clone();
                #[cfg(test)]
                PROFILE_MENU_ITEMS.with(|items| items.borrow_mut().clear());
                // Read as it opens, and built again as a write starts or
                // ends and its reload lands (`AppDropdown::follows_writes`)
                // and as any group's reason to refuse its items for the
                // window's own state changes (`AppDropdown::follows_refusal`,
                // `GitTurtle::profile_menu_refusal`), each row stating its
                // group's reason (`GitTurtle::profile_menu_reason`). Every
                // item it refuses says why, as the branch picker's do, so
                // the menu keys rest on it and a screen reader hears why:
                // what it waits for, a write, a profile save, the saved
                // profiles' first read or the repository's, in the room its
                // command leaves (`native_accessibility::waiting_item`), or
                // else a reason of its own beside it, where the saved
                // profiles or the repository could not be read, which no
                // wait's end changes (`native_accessibility::detailed_item`).
                // New profile… while the saved profiles were read or could
                // not be, and the saved profiles while the repository was,
                // were dimmed with nothing to say why, and a write's items
                // once were too. The header that opens the menu is drawn
                // only on the repository's page, so no item is refused for
                // another page. Retrying the profile store, which no write
                // touches, stays available.
                let wait = this.menu_wait();
                let reason = |group| this.profile_menu_reason(group);
                if let Some(profile) = &this.profile {
                    menu = menu.label(current_identity(profile)).separator();
                }
                if let Some(store) = &this.profiles.store {
                    // A heading titles the saved profiles; with none saved,
                    // one line says so instead of titling an empty group.
                    menu = menu.label(if store.definitions.is_empty() {
                        "No saved profiles"
                    } else {
                        "Saved Git profiles"
                    });
                    let assigned = path.as_ref().and_then(|path| store.assigned(path));
                    // A profile is applied to the repository: it waits for
                    // the read that opens it, and is unavailable where that
                    // read could not open it.
                    let saved = reason(MenuGroup::Saved);
                    for profile in &store.definitions {
                        let profile = profile.clone();
                        let owner = owner.clone();
                        let path = path.clone();
                        let checked = assigned.is_some_and(|current| current.id == profile.id);
                        menu = profile_menu_item(
                            menu,
                            Refusal::item(
                                format!("{} · {}", profile.label, profile.email).into(),
                                wait,
                                saved,
                            )
                            .checked(checked)
                            .on_click(move |_, window, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    if this.path == path {
                                        this.prepare_profile(profile.clone(), window, cx);
                                    }
                                });
                            }),
                        );
                    }
                } else {
                    menu = menu.label("Profiles are unavailable or still loading");
                }
                if let Some(error) = &this.profiles.error {
                    menu = menu.label(format!(
                        "Profiles: {}",
                        error.lines().next().unwrap_or(error)
                    ));
                }
                let create_owner = owner.clone();
                let manage_owner = owner.clone();
                // Creating a profile needs the saved profiles it joins, as
                // the manager's New profile… does: it waits for their first
                // read, and is unavailable where they could not be read.
                let create = reason(MenuGroup::Create);
                menu = profile_menu_item(
                    menu.separator(),
                    Refusal::item("New profile…".into(), wait, create).on_click(
                        move |_, window, cx| {
                            let _ = create_owner
                                .update(cx, |this, cx| this.edit_profile(None, window, cx));
                        },
                    ),
                );
                let manage = reason(MenuGroup::Manage);
                menu = profile_menu_item(
                    menu,
                    Refusal::item("Manage profiles…".into(), wait, manage).on_click(
                        move |_, window, cx| {
                            let _ =
                                manage_owner.update(cx, |this, cx| this.open_profiles(window, cx));
                        },
                    ),
                );
                if this.profile_store_failure().is_some() {
                    let retry_owner = owner.clone();
                    menu = profile_menu_item(
                        menu,
                        PopupMenuItem::new("Retry profile storage").on_click(
                            move |_, window, cx| {
                                let _ = retry_owner.update(cx, |this, cx| {
                                    if let Some(mutation) = this.profiles.failed.clone() {
                                        this.save_profile_mutation(mutation, None, window, cx);
                                    } else {
                                        this.load_profiles(window, cx);
                                    }
                                });
                            },
                        ),
                    );
                }
                menu
            })
            // A write's start or end builds the open menu again, and so does
            // a change in why it refuses any group of items for the window's
            // own state.
            .follows_writes(cx.entity().downgrade())
            .follows_refusal(Self::profile_menu_refusal)
            .into_any_element()
    }
    /// Whether the profile manager is refused now, on every route
    /// ([`Self::open_profiles`]): while a write runs or a profile is saved,
    /// and on a marked tab, as its menu item and the palette's command are
    /// (`profile_menu_reason`).
    fn profile_manager_refused(&self) -> bool {
        self.operation_busy.is_some()
            || self.profiles.saving
            || (self.page != AppPage::Projects && self.shown_tab_unavailable())
    }
    pub(super) fn open_profiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profile_manager_refused() {
            return;
        }
        let owner: std::rc::Rc<dyn ProfilesHost> =
            std::rc::Rc::new(AppProfilesHost(cx.entity().downgrade()));
        let path = self.path.clone();
        let target = self.repository.as_ref().filter(|_| self.page != AppPage::Projects).map(|repo| format!("Target: {}\n{}", self.project_name(repo.path()), repo.path().display())).unwrap_or_else(|| "Choose a repository to apply a profile. Saved profiles are available in every project.".into());
        let store = self.profiles.store.clone();
        let error = self.profiles.error.clone();
        let can_apply = self.repository.is_some() && self.page != AppPage::Projects;
        let body = FocusReveal::new(Trigger::Keyboard);
        #[cfg(test)]
        {
            self.profiles.manager = Some(body.clone());
        }
        // Built once: the dialog's builder runs at every render and clones
        // only the pointer.
        let manager = std::rc::Rc::new(Manager {
            owner,
            path,
            target,
            store,
            error,
            can_apply,
            body,
        });
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            let room = appearance::button_ring_room(cx);
            let manager = manager.clone();
            // In the dialog's content rather than its scrolling body, whose
            // scroller lays what it holds out at full height and scrolled it
            // with no cue: the profiles take what the cap leaves below the
            // title and above Done, which stays drawn, and scroll the rest,
            // cued. They keep the focus ring's room below their last
            // control, which the footer's gap gives back.
            dialog
                .title("Git profiles")
                .width(appearance::dialog_width(px(600.), window))
                .max_h(appearance::dialog_max_height(window))
                .gap(crate::tags::DIALOG_FOOTER_GAP - room)
                .content(move |content, window, cx| {
                    content.min_h_0().child(manager.render(window, cx))
                })
                .footer(crate::tags::dialog_footer("Done", None))
        });
        window.refresh();
    }
    fn prepare_profile(
        &mut self,
        definition: Definition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Refused on a marked tab, as its menu item is
        // (`profile_menu_reason`).
        if self.operation_busy.is_some()
            || self.profiles.saving
            || self.page == AppPage::Projects
            || self.shown_tab_unavailable()
        {
            return;
        }
        let Some(repo) = self.repository.clone() else {
            return;
        };
        let path = repo.path().to_owned();
        let identity = definition.identity();
        self.operation_busy = Some("Reviewing Git profile…");
        let response = self
            .operations
            .submit_read(move || repo.profile_plan(identity));
        cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| Err(anyhow::anyhow!("Profile preparation was interrupted")));
            let _ = this.update_in(cx, |this, window, cx| {
                if this.operation_busy == Some("Reviewing Git profile…") { this.operation_busy = None; }
                this.read_deferred_working(window, cx);
                if this.path.as_ref() != Some(&path) || this.page == AppPage::Projects { return; }
                match result {
                    Ok(plan) => {
                        let scope = if plan.private_worktree { "Only this worktree's existing private Git configuration will change." } else { "Repository configuration is shared with every linked worktree. Other worktrees inheriting these keys will also use this identity; private worktree overrides remain effective." };
                        let signing = definition.signing.as_ref().map(|s| format!("Existing signing reference: {}\nFormat: {} · Require signed commits: {} · Require signed tags: {} · Signed annotated tags: {}.\nExisting signing requirements are never disabled.", s.key.as_deref().unwrap_or("keep configured key"), s.format.as_deref().unwrap_or("keep configured format"), s.commits, s.tags, s.annotated_tags)).unwrap_or_else(|| "All existing signing settings and requirements remain inherited.".into());
                        let explanation = format!("Apply '{}' as {} <{}>\n\nWorktree: {}\nConfiguration: {}\n\n{scope}\n\n{signing}\n\nThis explicit action affects subsequent Git commits and annotated tags. Global configuration, hooks and credentials are preserved. Reopening a repository never reapplies a profile.", definition.label, definition.name, definition.email, plan.worktree.display(), plan.config_path.display());
                        this.profiles.prepared = Some(definition.clone());
                        this.confirm_git_write(format!("Apply {} profile", definition.label), explanation, "Apply profile", WriteCommand::ApplyProfile(Arc::new(plan)), window, cx);
                    }
                    Err(error) => this.operation_error = Some(crate::views::OperationFailure::of(&error)),
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }
    pub(super) fn submitted_profile(&self, plan: &ProfilePlan) -> Option<Definition> {
        self.profiles
            .prepared
            .as_ref()
            .filter(|profile| profile.identity() == plan.identity)
            .cloned()
    }
    pub(super) fn finish_profile_write(
        &mut self,
        path: &std::path::Path,
        profile: Definition,
        succeeded: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if succeeded {
            self.save_profile_mutation(
                Mutation::Assign {
                    worktree: path.to_owned(),
                    profile,
                },
                None,
                window,
                cx,
            );
        }
    }
    fn save_profile_mutation(
        &mut self,
        mutation: Mutation,
        form: Option<WeakEntity<ProfileForm>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profiles.saving {
            return;
        }
        self.profiles.saving = true;
        self.profiles.error = None;
        let write_mutation = mutation.clone();
        let response = self
            .preferences_writer
            .submit(move || Store::update(&write_mutation));
        cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Profile save ended without a result; inspect storage before retrying"
                ))
            });
            let _ = this.update_in(cx, |this, window, cx| {
                this.profiles.saving = false;
                match result {
                    Ok(store) => {
                        this.profiles.store = Some(store);
                        this.profiles.failed = None;
                        this.profiles.error = None;
                        if let Some(form) = &form {
                            let _ = form.update(cx, |form, cx| {
                                form.pending = false;
                                cx.notify();
                            });
                            let visible = form.upgrade().is_some_and(|form| form.read(cx).visible);
                            this.profiles.draft = None;
                            if visible {
                                window.close_dialog(cx);
                                // The manager shows the saved profile where
                                // it can open; where it cannot, as on a
                                // marked tab, the window's notice confirms
                                // the save, as it does a save with no form.
                                // The form closed there and nothing said
                                // the profile was saved.
                                if this.profile_manager_refused() {
                                    this.operation_notice = Some(PROFILES_SAVED.into());
                                } else {
                                    this.open_profiles(window, cx);
                                }
                            }
                        } else {
                            this.operation_notice = Some(PROFILES_SAVED.into());
                        }
                    }
                    Err(error) => {
                        let error = format!("{error:#}");
                        this.profiles.error = Some(error.clone());
                        this.profiles.failed = if form.is_some() { None } else { Some(mutation) };
                        // Said once: by the form's own line where the form
                        // shows, which the window's alert says, or else by the
                        // window's error. Both were said, the form's even
                        // while it was hidden.
                        let shown = form
                            .as_ref()
                            .and_then(|form| form.upgrade())
                            .filter(|form| form.read(cx).visible);
                        if let Some(form) = shown {
                            form.update(cx, |form, cx| {
                                form.pending = false;
                                crate::tags::set_error_line(&mut form.error, error, window, cx);
                                cx.notify();
                            });
                        } else {
                            this.operation_error =
                                Some(format!("Profile persistence: {error}").into());
                            if let Some(form) = &form {
                                let _ = form.update(cx, |form, cx| {
                                    form.pending = false;
                                    form.error = Some(error);
                                    cx.notify();
                                });
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn edit_profile(
        &mut self,
        previous: Option<Definition>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.operation_busy.is_some() || self.profiles.saving {
            return;
        }
        let owner: std::rc::Rc<dyn ProfilesHost> =
            std::rc::Rc::new(AppProfilesHost(cx.entity().downgrade()));
        let effective = self.profile.clone().unwrap_or_default();
        let form = self
            .profiles
            .draft
            .as_ref()
            .filter(|form| form.read(cx).previous == previous)
            .cloned()
            .unwrap_or_else(|| {
                cx.new(|cx| ProfileForm::new(owner, previous.clone(), effective, window, cx))
            });
        form.update(cx, |form, _| form.visible = true);
        self.profiles.draft = Some(form.clone());
        let focus = form.read(cx).label.read(cx).focus_handle(cx);
        let focus_form = form.downgrade();
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            let submit = form.clone();
            let cancel = form.clone();
            let shown = form.clone();
            // In the dialog's content, as the profiles dialog's body is: the
            // form takes what the cap leaves it and scrolls the rest, cued,
            // with the ring's room below its last control, which the
            // footer's gap gives back.
            dialog
                .title(if previous.is_some() {
                    "Edit Git profile"
                } else {
                    "Create Git profile"
                })
                .width(appearance::dialog_width(px(550.), window))
                .max_h(appearance::dialog_max_height(window))
                .gap(crate::tags::DIALOG_FOOTER_GAP - appearance::button_ring_room(cx))
                .content(move |content, _, _| content.min_h_0().child(shown.clone()))
                .footer(crate::tags::dialog_footer("Save profile", Some("Cancel")))
                .on_ok(move |_, window, cx| {
                    submit.update(cx, |form, cx| form.submit(window, cx));
                    false
                })
                .on_cancel(move |_, _, cx| {
                    cancel.update(cx, |form, _| form.visible = false);
                    true
                })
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
    fn delete_profile(
        &mut self,
        definition: Definition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |dialog, window, _| {
            let dialog = dialog.max_h(appearance::dialog_max_height(window));
            let owner = owner.clone(); let definition = definition.clone(); let explanation = format!("Delete the saved '{}' profile and its app assignments? Repository Git configuration remains as it is. Repositories, keys and drafts are preserved.", definition.label);
            dialog.kind(DialogKind::Alert).title("Delete saved profile").child(label("delete-profile-consequences", explanation))
                .footer(crate::tags::dialog_footer("Delete profile", Some("Cancel")))
                .on_ok(move |_, window, cx| { let _ = owner.update(cx, |this, cx| { if this.operation_busy.is_none() { this.save_profile_mutation(Mutation::Delete(definition.clone()), None, window, cx); } }); true })
        });
        window.refresh();
    }
}
