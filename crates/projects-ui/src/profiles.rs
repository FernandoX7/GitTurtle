use crate::{error_line, set_error_line};
use gitturtle_prefs::profiles::{Definition, Mutation, Signing, Store};
use gitturtle_ui::{
    Measured,
    a11y::text as label,
    appearance::{self, palette},
    button, edge_button, edge_row,
    focus_reveal::{FocusReveal, Trigger},
    ghost_pull,
    menu::{MenuWait, detailed_item, waiting_item},
    scroll_cue::ScrollCue,
};
use gpui_kit::{
    component::{
        Disableable, WindowExt,
        checkbox::Checkbox,
        input::{Input, InputState},
        menu::PopupMenuItem,
    },
    prelude::FluentBuilder,
    *,
};
use std::{borrow::Cow, path::PathBuf, rc::Rc};

pub trait ProfilesHost: 'static {
    fn open_profile_editor(&self, previous: Option<Definition>, window: &mut Window, cx: &mut App);
    fn prepare_profile(
        &self,
        definition: Definition,
        path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut App,
    );
    fn delete_profile(&self, definition: Definition, window: &mut Window, cx: &mut App);
    fn submit_profile_mutation(
        &self,
        mutation: Mutation,
        form: WeakEntity<ProfileForm>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool;
}

/// The height, at the default interface size, of the header's controls,
/// the profile picker's in either header: one height for the row's controls
/// (it was a 36 px tile in the full header beside the 28 px Settings).
pub const ROW_CONTROL: f32 = 28.;

/// The profile's icon, the person artwork, which only the profile draws.
pub const PROFILE_ICON: &str = "icons/user.svg";

/// What the profile menu's items wait for while a profile is saved, which
/// refuses choosing, creating and managing profiles until it ends: the
/// label the profile form shows meanwhile, heard in an item's name as
/// "available when saving profile finishes".
pub const SAVING_PROFILE: &str = "Saving profile…";
/// What New profile… waits for until the saved profiles it joins are first
/// read.
pub const LOADING_PROFILES: &str = "Loading profiles…";
/// Why New profile… is unavailable where the saved profiles could not be
/// read: a profile joins them, as the manager's New profile… does, and
/// Retry profile storage, below it, reads them again.
pub const STORAGE_UNAVAILABLE: &str = "Storage unavailable";
/// Why a saved profile cannot be applied where the repository could not be
/// read, or on a marked tab: applying one writes that repository's
/// configuration.
pub const REPOSITORY_UNAVAILABLE: &str = "Repository unavailable";
/// What the window's notice says of a profile save no open manager shows.
pub const PROFILES_SAVED: &str = "Profile preferences saved";

/// The profile menu's groups of items, each refused for a reason of its
/// own ([`GitTurtle::profile_menu_reason`]), in the menu's order.
#[derive(Clone, Copy)]
pub enum MenuGroup {
    /// The saved profiles, listed once they are read, each applied to the
    /// repository.
    Saved,
    /// New profile…, which joins the saved profiles.
    Create,
    /// Manage profiles…, which needs neither.
    Manage,
}

impl MenuGroup {
    /// Every group, which the menu's key reads
    /// ([`GitTurtle::profile_menu_refusal`]).
    pub const ALL: [Self; 3] = [Self::Saved, Self::Create, Self::Manage];
}

/// Why a group of the profile menu's items is refused for the window's own
/// state rather than a write's ([`GitTurtle::profile_menu_reason`]).
#[derive(Clone, Copy)]
pub enum Refusal {
    /// A reason of its own, which no wait's end changes, drawn beside its
    /// command (`native_accessibility::detailed_item`): the saved profiles
    /// or the repository could not be read.
    Own(&'static str),
    /// What it waits for, by the label of what runs, in the room its
    /// command leaves (`native_accessibility::waiting_item`), after a
    /// write, which comes first: a profile save, the saved profiles' first
    /// read or the repository's.
    Waits(&'static str),
}

impl Refusal {
    /// The text it states, which the menu's key compares
    /// ([`GitTurtle::profile_menu_refusal`]): a reason of an item's own is
    /// never the label of a wait.
    pub fn text(self) -> &'static str {
        match self {
            Self::Own(reason) | Self::Waits(reason) => reason,
        }
    }

    /// `label`'s item, refused for `reason`, the first that holds of a
    /// reason of its own, the write's `wait` and what it waits for.
    pub fn item(
        label: SharedString,
        wait: Option<MenuWait>,
        reason: Option<Self>,
    ) -> PopupMenuItem {
        match reason {
            Some(Self::Own(reason)) => detailed_item(label, reason),
            reason => waiting_item(
                label,
                false,
                wait.or(reason.map(|reason| MenuWait::named(reason.text()))),
            ),
        }
    }
}

/// What the header picker's label is made of
/// ([`GitTurtle::profile_label`]): borrowed from the window's state where it
/// is compared, owned where a cache keeps it ([`Self::owned`]).
#[derive(Clone, PartialEq)]
pub enum ProfileLabel<'a> {
    /// The profile assigned to the worktree, by its label, and whether the
    /// effective identity differs from it.
    Assigned { label: Cow<'a, str>, differs: bool },
    /// The effective author's name, with no profile assigned.
    Effective(Cow<'a, str>),
    /// Neither: the picker says "Profiles".
    None,
}

impl ProfileLabel<'_> {
    /// The label as the picker draws it.
    pub fn text(self) -> String {
        #[cfg(any(test, feature = "test-support"))]
        PROFILE_LABELS_BUILT.with(|built| built.set(built.get() + 1));
        match self {
            Self::Assigned { label, differs } => {
                format!("{label}{}", if differs { " · differs" } else { "" })
            }
            Self::Effective(name) => name.into_owned(),
            Self::None => "Profiles".into(),
        }
    }

    /// This label as a key a cache keeps, owning what it borrowed.
    pub fn owned(&self) -> ProfileLabel<'static> {
        match self {
            Self::Assigned { label, differs } => ProfileLabel::Assigned {
                label: Cow::Owned(String::from(&**label)),
                differs: *differs,
            },
            Self::Effective(name) => ProfileLabel::Effective(Cow::Owned(String::from(&**name))),
            Self::None => ProfileLabel::None,
        }
    }
}

/// Whether an assigned profile matches the effective identity, by both.
type ProfileMatches = std::cell::RefCell<Measured<(Definition, gitturtle_core::GitProfile), bool>>;
/// The picker's label as drawn, with its accessible name, by what it is
/// made of.
type ProfileTitles =
    std::cell::RefCell<Measured<ProfileLabel<'static>, (SharedString, SharedString)>>;
/// The picker's tooltip as drawn, by the effective identity's name, email
/// and whether its configuration is the worktree's own, if any.
type ProfileTooltips = std::cell::RefCell<Measured<Option<(String, String, bool)>, SharedString>>;

thread_local! {
    /// Whether each assigned profile drawn lately matches the effective
    /// identity, by both ([`GitTurtle::profile_label`]).
    pub static PROFILE_MATCHES: ProfileMatches =
        const { std::cell::RefCell::new(Measured::new()) };
    /// The picker's label as drawn lately, by what it is made of
    /// ([`GitTurtle::shown_profile_title`]).
    pub static PROFILE_TITLES: ProfileTitles =
        const { std::cell::RefCell::new(Measured::new()) };
    /// The picker's tooltip as drawn lately, by what it is made of
    /// ([`GitTurtle::shown_profile_tooltip`]).
    pub static PROFILE_TOOLTIPS: ProfileTooltips =
        const { std::cell::RefCell::new(Measured::new()) };
}

/// Empties [`PROFILE_MATCHES`], [`PROFILE_TITLES`] and [`PROFILE_TOOLTIPS`],
/// for a test that counts what the picker formats: a GPUI test's seeds
/// share the thread and its caches, so from the second seed on an identity
/// the first drew is kept.
#[cfg(any(test, feature = "test-support"))]
pub fn forget_picker_text() {
    PROFILE_MATCHES.with_borrow_mut(|kept| *kept = Measured::new());
    PROFILE_TITLES.with_borrow_mut(|kept| *kept = Measured::new());
    PROFILE_TOOLTIPS.with_borrow_mut(|kept| *kept = Measured::new());
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many times the picker's label was formatted
    /// ([`ProfileLabel::text`]), for a test.
    pub static PROFILE_LABELS_BUILT: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
    /// How many times the picker's accessible name or its tooltip was
    /// formatted, for a test.
    pub static PROFILE_PICKER_TEXT_FORMATTED: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
    /// The picker's accessible name and tooltip as last drawn, for a test:
    /// a Button writes no accessibility node a test can read.
    pub static PROFILE_PICKER_DRAWN: std::cell::RefCell<Option<(SharedString, SharedString)>> =
        const { std::cell::RefCell::new(None) };
}

/// The profile menu's first line: the identity Git authors with now, after
/// "Current:", so it is not read as one of the saved profiles below it. A
/// missing name or email is left out rather than drawn as empty brackets.
pub fn current_identity(profile: &gitturtle_core::GitProfile) -> String {
    let name = profile.name.trim();
    let email = profile.email.trim();
    match (name.is_empty(), email.is_empty()) {
        (false, false) => format!("Current: {name} <{email}>"),
        (false, true) => format!("Current: {name}"),
        (true, false) => format!("Current: <{email}>"),
        (true, true) => "Current: no Git identity".into(),
    }
}

/// What the profiles dialog shows, captured as it opens, and the scroll of
/// its body.
pub struct Manager {
    pub owner: Rc<dyn ProfilesHost>,
    pub path: Option<PathBuf>,
    pub target: String,
    pub store: Option<Store>,
    pub error: Option<String>,
    pub can_apply: bool,
    /// The body's scroll, which reveals the control Tab moves onto.
    pub body: FocusReveal,
}

impl Manager {
    /// The dialog's body. It has no height of its own past its 430 px: it
    /// shrinks to what the dialog's cap leaves it and scrolls the rest, cued
    /// by its scrollbar, or by its fades where its track is too short for a
    /// thumb (`tags::ScrollCue`), and a control the keyboard moves focus
    /// onto scrolls into view with its ring (`focus_reveal`). It keeps the
    /// ring's room around its controls, given back through its margin, so
    /// nothing moves, and a wrapper keeps the room below them inside the
    /// dialog's clip, as the branch chooser does. Laid out at full height in
    /// the dialog's scrolling body, at 461 × 490 it ran below the fold with
    /// nothing to say more lay past it.
    pub fn render(&self, window: &mut Window, cx: &mut App) -> Div {
        let p = palette(cx);
        let room = appearance::button_ring_room(cx);
        let body = &self.body;
        body.reveal(window, cx);
        let create = body.focus("new-git-profile", cx);
        let mut head = vec![None, None];
        if self.error.is_some() {
            head.push(None);
        }
        head.push(Some(create.clone()));
        let (owner, path, can_apply) = (&self.owner, &self.path, self.can_apply);
        let create_owner = owner.clone();
        let cue = ScrollCue::revealing(body, room);
        // New profile…, a ghost Button at the dialog's text edge, stands its
        // "+" on that edge, its frame its pull before it (DESIGN.md, "One
        // left edge"); the body keeps the pull with the ring's room on its
        // left, given back through its margin, so its clip cuts neither.
        let lead = ghost_pull(window) + room;
        div().flex().flex_col().min_h_0().pb(room).child(cue.list(div().on_children_prepainted(cue.observe(body.observe())).id("profile-manager-content").debug_selector(|| "profile-manager-content".into()).max_h(px(430.) + room * 2.).min_h_0().overflow_y_scroll().track_scroll(body.scroll()).p(room).m(-room).pl(lead).ml(-lead).flex().flex_col().gap_3()
            .child(div().flex().flex_col().gap_3().on_children_prepainted(body.controls(head, room))
                .child(label("profiles-context", self.target.clone()).text_size(appearance::ui_text(12.)))
                .child(label("profiles-purpose", "Profiles choose Git author identity. Provider sign-in, credential helpers and private keys stay separate. Editing or deleting a definition does not change Git configuration.").text_size(appearance::ui_text(12.)).text_color(rgb(p.muted)))
                .children(self.error.as_ref().map(|error| label("profiles-error", error.clone()).text_color(rgb(p.warning))))
                .child(edge_row(window).child(button("new-git-profile", "New profile…", "plus", false).track_focus(&create).debug_selector(|| "new-git-profile".into()).flex_shrink(1.).disabled(self.store.is_none()).on_click(move |_, window, cx| { window.close_dialog(cx); create_owner.open_profile_editor(None, window, cx); }))))
            .children(self.store.iter().flat_map(|store| &store.definitions).enumerate().map(|(index, profile)| {
                let apply_owner = owner.clone(); let edit_owner = owner.clone(); let delete_owner = owner.clone();
                let apply_profile = profile.clone(); let edit_profile = profile.clone(); let delete_profile = profile.clone(); let path = path.clone();
                let focus = ["apply-profile", "edit-profile", "delete-profile"].map(|id| body.focus((id, index), cx));
                div().p_3().rounded(px(8.)).border_1().border_color(rgb(p.border)).flex().flex_col().gap_2()
                    .child(div().text_size(appearance::ui_text(13.)).font_weight(FontWeight::SEMIBOLD).child(profile.label.clone()))
                    .child(div().text_size(appearance::ui_text(12.)).child(format!("{} <{}>", profile.name, profile.email)))
                    .child(div().flex().gap_2().on_children_prepainted(body.controls(focus.iter().cloned().map(Some).collect(), room))
                        .child(button(("apply-profile", index), "Apply…", "", false).track_focus(&focus[0]).debug_selector(move || format!("apply-profile-{index}")).disabled(!can_apply).on_click(move |_, window, cx| { window.close_dialog(cx); apply_owner.prepare_profile(apply_profile.clone(), path.clone(), window, cx); }))
                        .child(button(("edit-profile", index), "Edit…", "", false).track_focus(&focus[1]).debug_selector(move || format!("edit-profile-{index}")).on_click(move |_, window, cx| { window.close_dialog(cx); edit_owner.open_profile_editor(Some(edit_profile.clone()), window, cx); }))
                        .child(button(("delete-profile", index), "Delete…", "", false).track_focus(&focus[2]).debug_selector(move || format!("delete-profile-{index}")).on_click(move |_, window, cx| { window.close_dialog(cx); delete_owner.delete_profile(delete_profile.clone(), window, cx); })))
            })), "profile-manager-scrollbar").min_h_0())
    }
}

pub struct ProfileForm {
    pub owner: Rc<dyn ProfilesHost>,
    pub previous: Option<Definition>,
    id: String,
    pub label: Entity<InputState>,
    pub name: Entity<InputState>,
    pub email: Entity<InputState>,
    signing: Signing,
    current_signing: Signing,
    capture_signing: bool,
    pub pending: bool,
    pub visible: bool,
    pub error: Option<String>,
    /// The form's scroll, which reveals the field or control Tab moves onto.
    pub body: FocusReveal,
}
impl ProfileForm {
    pub fn new(
        owner: Rc<dyn ProfilesHost>,
        previous: Option<Definition>,
        effective: gitturtle_core::GitProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let id = previous.as_ref().map(|p| p.id.clone()).unwrap_or_else(|| {
            format!(
                "profile-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            )
        });
        let text = |value: String,
                    placeholder: &'static str,
                    window: &mut Window,
                    cx: &mut Context<Self>| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(value)
                    .placeholder(placeholder)
            })
        };
        Self {
            owner,
            id,
            label: text(
                previous
                    .as_ref()
                    .map(|p| p.label.clone())
                    .unwrap_or_default(),
                "Personal or Work",
                window,
                cx,
            ),
            name: text(
                previous
                    .as_ref()
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| effective.name.clone()),
                "Git author name",
                window,
                cx,
            ),
            email: text(
                previous
                    .as_ref()
                    .map(|p| p.email.clone())
                    .unwrap_or_else(|| effective.email.clone()),
                "author@example.com",
                window,
                cx,
            ),
            signing: previous
                .as_ref()
                .and_then(|p| p.signing.clone())
                .unwrap_or_else(|| Signing::capture(&effective)),
            current_signing: Signing::capture(&effective),
            capture_signing: previous.as_ref().is_some_and(|p| p.signing.is_some()),
            previous,
            pending: false,
            visible: true,
            error: None,
            body: FocusReveal::new(Trigger::Keyboard),
        }
    }
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let definition = Definition {
            id: self.id.clone(),
            label: self.label.read(cx).value().trim().into(),
            name: self.name.read(cx).value().trim().into(),
            email: self.email.read(cx).value().trim().into(),
            signing: self.capture_signing.then(|| self.signing.clone()),
        };
        if let Err(error) = definition.validate() {
            set_error_line(&mut self.error, format!("{error:#}"), window, cx);
            cx.notify();
            return;
        }
        let form = cx.entity().downgrade();
        let mutation = Mutation::Save {
            previous: self.previous.clone(),
            definition,
        };
        let accepted = self
            .owner
            .submit_profile_mutation(mutation, form, window, cx);
        self.pending = accepted;
        if !accepted {
            set_error_line(
                &mut self.error,
                "Wait for the current operation before editing profiles.",
                window,
                cx,
            );
        }
        cx.notify();
    }
}
impl Render for ProfileForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        // The form has no height of its own past its 420 px: it shrinks to
        // what the dialog's cap leaves it and scrolls the rest, cued
        // (`tags::ScrollCue`), and the field or control Tab moves onto
        // scrolls into view with its ring's room. It keeps that room around
        // its controls, given back through its margin, so nothing moves, and
        // a wrapper keeps the room below them inside the dialog's clip. Laid
        // out at full height in the dialog's scrolling body, at 461 × 490 it
        // ran below the fold with nothing to say more lay past it.
        let room = appearance::button_ring_room(cx);
        self.body.reveal(window, cx);
        let [label_field, name_field, email_field] =
            [&self.label, &self.name, &self.email].map(|field| field.read(cx).focus_handle(cx));
        let signing = self.body.focus("profile-capture-signing", cx);
        let signer = self.body.focus("profile-use-current-signer", cx);
        // The form's children in order, those that take focus with their
        // handle.
        let controls = vec![
            None,
            Some(label_field),
            None,
            Some(name_field),
            None,
            Some(email_field),
            Some(signing.clone()),
            Some(signer.clone()),
        ];
        let cue = ScrollCue::revealing(&self.body, room);
        // Use current repository signing settings, a ghost Button at the
        // dialog's text edge, stands its label on that edge, its frame its
        // pull before it, and wraps rather than run past the form's column
        // (`edge_button`); the form keeps the pull with the ring's room on
        // its left, given back through its margin, so its clip cuts neither.
        let lead = ghost_pull(window) + room;
        div().flex().flex_col().min_h_0().pb(room).child(cue.list(div().on_children_prepainted(cue.observe(self.body.observe())).id("profile-form").debug_selector(|| "profile-form".into()).max_h(px(420.) + room * 2.).min_h_0().overflow_y_scroll().track_scroll(self.body.scroll()).p(room).m(-room).pl(lead).ml(-lead).flex().flex_col()
            .child(div().flex().flex_col().gap_3().on_children_prepainted(self.body.controls(controls, room))
            .child(label("profile-label", "Profile name").text_size(appearance::ui_text(12.))).child(Input::new(&self.label).aria_label("Profile name").disabled(self.pending))
            .child(label("profile-author-label", "Git author name").text_size(appearance::ui_text(12.))).child(Input::new(&self.name).aria_label("Profile Git author name").disabled(self.pending))
            .child(label("profile-email-label", "Git author email").text_size(appearance::ui_text(12.))).child(Input::new(&self.email).aria_label("Profile Git author email").disabled(self.pending))
            .child(Checkbox::new("profile-capture-signing").track_focus(&signing).label("Include the existing signing configuration").checked(self.capture_signing).disabled(self.pending).on_click(cx.listener(|this, checked: &bool, _, cx| { this.capture_signing = *checked; cx.notify(); })))
            .child(edge_row(window).child(edge_button("profile-use-current-signer", "Use current repository signing settings").track_focus(&signer).debug_selector(|| "profile-use-current-signer".into()).disabled(self.pending).on_click(cx.listener(|this, _, _, cx| { this.signing = this.current_signing.clone(); this.capture_signing = true; cx.notify(); }))))
            .when(self.capture_signing, |element| element.child(label("profile-signing-reference", format!("Key reference: {}\nFormat: {} · Commit signing: {} · Tag signing: {} · Annotated signing: {}", self.signing.key.as_deref().unwrap_or("Keep repository key"), self.signing.format.as_deref().unwrap_or("Keep repository format"), self.signing.commits, self.signing.tags, self.signing.annotated_tags)).text_size(appearance::ui_text(11.)).text_color(rgb(p.muted))))
            .child(label("profile-save-explanation", "Save creates or edits this reusable profile. Apply it separately to a reviewed repository. Existing signing requirements remain enabled; unavailable keys produce Git errors without an unsigned fallback.").debug_selector(|| "profile-save-explanation".into()).text_size(appearance::ui_text(12.)).text_color(rgb(p.muted)))
            .when(self.pending, |element| element.child(label("profile-save-pending", "Saving profile…").text_color(rgb(p.accent))))
            .children(self.error.as_ref().map(|error| error_line("profile-form-error", error, None, window, cx).text_color(rgb(p.warning))))), "profile-form-scrollbar").min_h_0())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use gitturtle_core::GitProfile;

    /// The identity line leaves out what Git has not set rather than drawing
    /// empty brackets.
    #[test]
    fn the_current_identity_leaves_out_what_is_not_set() {
        let identity = |name: &str, email: &str| {
            current_identity(&GitProfile {
                name: name.into(),
                email: email.into(),
                ..Default::default()
            })
        };
        assert_eq!(
            identity("GitTurtle QA", "qa@example.invalid"),
            "Current: GitTurtle QA <qa@example.invalid>"
        );
        assert_eq!(identity("GitTurtle QA", ""), "Current: GitTurtle QA");
        assert_eq!(
            identity(" ", "qa@example.invalid"),
            "Current: <qa@example.invalid>"
        );
        assert_eq!(identity("", ""), "Current: no Git identity");
    }
}
