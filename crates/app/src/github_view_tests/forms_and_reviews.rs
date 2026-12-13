use super::super::*;
use super::helpers::*;
use core::prelude::v1::test;

/// [`send_creation`] with Send to GitHub pressed by a click, which leaves no Return going
/// down or coming up behind it.
async fn click_creation(
    app: &Entity<GitTurtle>,
    panel: &Entity<Panel>,
    script: &github::Scripted,
    at: (u8, f32, f32),
    answer: (u16, &str),
    cx: &mut VisualTestContext,
) {
    use crate::tags::tests::draw;
    review_creation(app, panel, script, at, answer, false, cx).await;
    let send = whole_in_body(cx, "github-confirm-send", "Send to GitHub");
    cx.simulate_click(send.center(), Modifiers::none());
    settle_panel(app, cx).await;
    draw(cx);
    assert_eq!(script.asked("POST", "/pulls"), 1, "one creation was sent");
}

/// The creation drafts `saved` holds, each as [`form`] gives one.
fn creations(saved: &[Draft]) -> Vec<(String, String, bool)> {
    saved
        .iter()
        .filter_map(|draft| match draft {
            Draft::Pull(pull) => Some((pull.title.clone(), pull.body.clone(), pull.draft)),
            _ => None,
        })
        .collect()
}

/// Asserts that the draft store on disk and the panel's Recover drafts each hold `form`
/// as their one creation draft.
fn assert_one_creation_saved(
    panel: &Entity<Panel>,
    form: &(String, String, bool),
    when: &str,
    cx: &mut VisualTestContext,
) {
    let stored = creations(&drafts::load().expect("the draft store"));
    let one = std::slice::from_ref(form);
    assert_eq!(stored, one, "{when}: the draft store");
    let listed = panel.read_with(cx, |panel, _| creations(&panel.saved));
    assert_eq!(listed, one, "{when}: Recover drafts");
}

/// A pointer's click on `selector`, drawn whole in the body's view, and what follows it.
async fn click_in_body(
    app: &Entity<GitTurtle>,
    selector: &'static str,
    cx: &mut VisualTestContext,
) {
    let control = whole_in_body(cx, selector, "before its click");
    cx.simulate_click(control.center(), Modifiers::none());
    settle_panel(app, cx).await;
    crate::tags::tests::draw(cx);
}

/// [`creation_panel`]'s panel open at 13 pt in a 1,480 × 973 window, with `typed` typed
/// into its form's title and into its description.
async fn typed_form<'a>(
    cx: &'a mut TestAppContext,
    rows: Vec<PullRequest>,
    typed: &str,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    Entity<Panel>,
    github::Scripted,
    &'a mut VisualTestContext,
) {
    use crate::tags::tests::draw;
    let (fixture, app, panel, script, cx) = creation_panel(cx, rows, "feature");
    cx.simulate_resize(size(px(1480.), px(973.)));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    draw(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
    settle_panel(&app, cx).await;
    draw(cx);
    let before = form(&panel, cx);
    for description in [false, true] {
        cx.update(|window, cx| {
            let panel = panel.read(cx);
            let field = if description {
                panel.body.read(cx).focus_handle(cx)
            } else {
                panel.title.read(cx).focus_handle(cx)
            };
            field.focus(window, cx)
        });
        draw(cx);
        cx.simulate_input(typed);
        draw(cx);
    }
    let after = form(&panel, cx);
    for (before, after) in [(&before.0, &after.0), (&before.1, &after.1)] {
        assert!(
            after.len() == before.len() + typed.len() && after.contains(typed),
            "typing reaches the title and the description: {after:?}"
        );
    }
    (fixture, app, panel, script, cx)
}

/// A new pull request's description outlasts leaving its form and coming back: with a
/// title and a description typed, Pull requests saves the draft and shows the list, and
/// New pull request opens the form on what it held, the store and Recover drafts holding
/// that draft once. Opening the form cleared the description, which is the review body's
/// field too, and then saved the title with no description over the draft it had just
/// saved: the text was gone from the form and from the store.
#[gpui::test]
async fn a_description_outlasts_leaving_the_form_and_coming_back(cx: &mut TestAppContext) {
    let (_fixture, app, panel, _script, cx) = typed_form(cx, Vec::new(), " typed").await;
    let typed = form(&panel, cx);
    click_in_body(&app, "github-create-back", cx).await;
    assert!(
        panel.read_with(cx, |panel, _| !panel.create),
        "Pull requests shows the list"
    );
    assert_one_creation_saved(&panel, &typed, "back at the list", cx);
    click_in_body(&app, "github-create", cx).await;
    assert!(
        panel.read_with(cx, |panel, _| panel.create),
        "New pull request opens the form"
    );
    assert_eq!(form(&panel, cx), typed, "the form holds what was typed");
    assert_one_creation_saved(&panel, &typed, "back in the form", cx);
}

/// The form opens on its saved draft once a pull request was opened in between: opening
/// one puts its review's text, here none, in the field the description shares, so the
/// description comes back from the draft saved as the form was left.
#[gpui::test]
async fn a_description_outlasts_a_pull_request_opened_in_between(cx: &mut TestAppContext) {
    let (_fixture, app, panel, script, cx) = typed_form(cx, rows_holding_seven(), " typed").await;
    let typed = form(&panel, cx);
    click_in_body(&app, "github-create-back", cx).await;
    answer_opening(&script);
    click_in_body(&app, "github-pr-7", cx).await;
    assert_eq!(
        panel.read_with(cx, |panel, cx| {
            let opened = panel.pull.as_ref().map(|pull| pull.number);
            (opened, panel.body.read(cx).value().to_string())
        }),
        (Some(7), String::new()),
        "the opened pull request's review has no text: {:?}",
        panel.read_with(cx, |panel, _| panel.error.clone())
    );
    click_in_body(&app, "github-create", cx).await;
    assert!(panel.read_with(cx, |panel, _| panel.create && panel.pull.is_none()));
    assert_eq!(form(&panel, cx), typed, "the form holds what was typed");
    assert_one_creation_saved(&panel, &typed, "back in the form", cx);
}

/// A form that could not be saved keeps its text through Pull requests and New pull
/// request: with a destination that names no repository the draft is not saved, as its
/// status says, and the window is all that holds what was typed since.
#[gpui::test]
async fn a_form_that_could_not_be_saved_keeps_its_description(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, _script, cx) = typed_form(cx, Vec::new(), " typed").await;
    let before = form(&panel, cx);
    // What the store took while the destination named a repository.
    let stored = creations(&drafts::load().expect("the draft store"));
    assert_eq!(stored.len(), 1);
    cx.update(|window, cx| {
        let destination = panel.read(cx).destination.clone();
        destination.update(cx, |input, cx| input.set_value("nowhere", window, cx));
        let description = panel.read(cx).body.read(cx).focus_handle(cx);
        description.focus(window, cx)
    });
    settle_panel(&app, cx).await;
    draw(cx);
    cx.simulate_input(" more");
    draw(cx);
    let typed = form(&panel, cx);
    assert_eq!(typed.1.len(), before.1.len() + " more".len());
    click_in_body(&app, "github-create-back", cx).await;
    assert!(panel.read_with(cx, |panel, _| !panel.create));
    click_in_body(&app, "github-create", cx).await;
    assert!(panel.read_with(cx, |panel, _| panel.create));
    assert_eq!(form(&panel, cx), typed, "the form holds what was typed");
    assert_eq!(
        creations(&drafts::load().expect("the draft store")),
        stored,
        "the store keeps the draft it took"
    );
}

/// The draft a store saved in an earlier run holds for `feature` onto `main` in
/// `fixture/repo`, as [`form`] gives one: Ready, with a title and a description.
fn stored_form() -> (String, String, bool) {
    ("Saved title".into(), "Saved description".into(), false)
}

/// A window on an empty repository whose draft store holds [`stored_form`], and a new
/// panel over it for `destination` with `head` as its branch, nothing typed: closed and
/// warm at 13 pt in a 1,480 × 973 window.
fn stored_panel<'a>(
    cx: &'a mut TestAppContext,
    destination: &str,
    head: &str,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    Entity<Panel>,
    &'a mut VisualTestContext,
) {
    let (fixture, app, cx) = repository_window(cx);
    let (title, body, draft) = stored_form();
    drafts::save(Draft::Pull(NewPull {
        repository: Repository::parse("fixture/repo").unwrap(),
        title,
        body,
        head: "feature".into(),
        base: "main".into(),
        draft,
        expected_head: None,
        expected_base: None,
    }))
    .expect("the draft store");
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let panel = cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        let panel = cx.new(|cx| Panel::new(app.downgrade(), repo, head.into(), window, cx));
        panel.update(cx, |panel, cx| {
            panel.scripted = Some(github::Scripted::default());
            panel.account = Some(github::Scripted::LOGIN.into());
            panel.notice = None;
            panel
                .destination
                .update(cx, |input, cx| input.set_value(destination, window, cx));
            panel.close(window, cx);
        });
        panel
    });
    cx.simulate_resize(size(px(1480.), px(973.)));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    crate::tags::tests::draw(cx);
    (fixture, app, panel, cx)
}

/// A new panel opens the form on the draft saved for its head and base, whole: its
/// title, its description and Ready, with the store and Recover drafts holding it once.
/// It opened empty, and the first title typed was saved with no description over it.
#[gpui::test]
async fn a_new_panel_opens_the_form_on_its_saved_draft_whole(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, cx) = stored_panel(cx, "fixture/repo", "feature");
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
    settle_panel(&app, cx).await;
    draw(cx);
    assert_eq!(form(&panel, cx), (String::new(), String::new(), true));
    click_in_body(&app, "github-create", cx).await;
    assert!(panel.read_with(cx, |panel, _| panel.create));
    assert_eq!(form(&panel, cx), stored_form(), "the saved draft, whole");
    assert_one_creation_saved(&panel, &stored_form(), "in the form", cx);
}

/// A form left for one repository opens for another on that repository's saved draft,
/// whole, both drafts kept: what it held is saved under the key it was left with, so the
/// form shows the draft of the key it has now rather than writing the other's text over
/// it. The title alone was saved over the second repository's draft.
#[gpui::test]
async fn a_form_reopened_for_another_repository_shows_the_draft_saved_for_it(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, cx) = stored_panel(cx, "fixture/other", "feature");
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
    settle_panel(&app, cx).await;
    draw(cx);
    click_in_body(&app, "github-create", cx).await;
    for description in [false, true] {
        cx.update(|window, cx| {
            let panel = panel.read(cx);
            let field = if description {
                panel.body.read(cx).focus_handle(cx)
            } else {
                panel.title.read(cx).focus_handle(cx)
            };
            field.focus(window, cx)
        });
        draw(cx);
        cx.simulate_input("Typed for another");
        draw(cx);
    }
    let typed = form(&panel, cx);
    assert_eq!(typed.1, "Typed for another");
    click_in_body(&app, "github-create-back", cx).await;
    cx.update(|window, cx| {
        let destination = panel.read(cx).destination.clone();
        destination.update(cx, |input, cx| input.set_value("fixture/repo", window, cx));
    });
    draw(cx);
    click_in_body(&app, "github-create", cx).await;
    assert_eq!(form(&panel, cx), stored_form(), "the saved draft, whole");
    let stored = creations(&drafts::load().expect("the draft store"));
    assert!(
        stored.len() == 2 && stored.contains(&typed) && stored.contains(&stored_form()),
        "both drafts stay in the store: {stored:?}"
    );
}

/// A form opened before the saved drafts are read takes its draft as they land: the
/// panel's local read waits behind other work, the form opens with nothing in it, and
/// the read's landing fills it, where nothing was typed meanwhile.
#[gpui::test]
async fn a_form_opened_before_the_drafts_are_read_takes_its_draft_as_they_land(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, cx) = stored_panel(cx, "fixture/repo", "feature");
    let reading = app.read_with(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
    draw(cx);
    let create = whole_in_body(cx, "github-create", "New pull request");
    cx.simulate_click(create.center(), Modifiers::none());
    draw(cx);
    assert!(panel.read_with(cx, |panel, _| panel.create && panel.saved.is_empty()));
    assert_eq!(form(&panel, cx), (String::new(), String::new(), true));
    drop(reading);
    settle_panel(&app, cx).await;
    draw(cx);
    settle_panel(&app, cx).await;
    assert_eq!(form(&panel, cx), stored_form(), "the saved draft, whole");
    assert_one_creation_saved(&panel, &stored_form(), "in the form", cx);
}

/// An edit of the head or of the destination that brings the open form to a saved
/// draft's key shows that draft whole once the edited field is left, with its Ready, and
/// never saves an emptier draft over it: a form holding nothing takes it, and so does one
/// with a title typed for another head, whose title is saved under the key it was typed
/// for, since a form is never filled from two drafts. Nothing is taken while the field
/// keeps focus. A title typed while the destination named no repository has no key, so
/// it stays in the form and the saved draft stays in the store. The typed title was once
/// saved with no description over the saved draft; and later the form kept the typed
/// title over the saved description, and that was saved, the saved title gone.
async fn assert_an_edit_onto_a_saved_draft_takes_it(
    cx: &mut TestAppContext,
    destination: bool,
    titled: bool,
) {
    use crate::tags::tests::draw;
    // The field the edit types into starts with nothing in it.
    let (first, head) = if destination {
        ("", "feature")
    } else {
        ("fixture/repo", "")
    };
    let (_fixture, app, panel, cx) = stored_panel(cx, first, head);
    // An active window, as one typed in is: an inactive one reports no field left.
    cx.update(|window, cx| {
        window.activate_window();
        app.update(cx, |app, cx| app.open_github(window, cx))
    });
    settle_panel(&app, cx).await;
    draw(cx);
    click_in_body(&app, "github-create", cx).await;
    assert_eq!(form(&panel, cx), (String::new(), String::new(), true));
    if titled {
        cx.update(|window, cx| {
            let title = panel.read(cx).title.read(cx).focus_handle(cx);
            title.focus(window, cx)
        });
        draw(cx);
        cx.simulate_input("Typed title");
        draw(cx);
    }
    let typed = form(&panel, cx);
    cx.update(|window, cx| {
        let panel = panel.read(cx);
        let field = if destination {
            &panel.destination
        } else {
            &panel.head
        };
        field.read(cx).focus_handle(cx).focus(window, cx)
    });
    draw(cx);
    cx.simulate_input(if destination {
        "fixture/repo"
    } else {
        "feature"
    });
    settle_panel(&app, cx).await;
    draw(cx);
    assert_eq!(
        form(&panel, cx),
        typed,
        "nothing is taken while the field keeps focus"
    );
    leave_for_title(&app, &panel, cx).await;
    let expected = if titled && destination {
        typed.clone()
    } else {
        stored_form()
    };
    assert_eq!(
        form(&panel, cx),
        expected,
        "the form once the field is left"
    );
    // Pull requests saves what the form holds.
    click_in_body(&app, "github-create-back", cx).await;
    let stored = creations(&drafts::load().expect("the draft store"));
    let kept = if titled && !destination {
        vec![stored_form(), typed]
    } else {
        vec![stored_form()]
    };
    assert_eq!(
        stored, kept,
        "the saved draft stays whole in the store, beside a title typed for another head"
    );
}

#[gpui::test]
async fn a_head_edited_onto_a_saved_draft_shows_it_whole(cx: &mut TestAppContext) {
    assert_an_edit_onto_a_saved_draft_takes_it(cx, false, false).await;
}

#[gpui::test]
async fn a_head_edited_onto_a_saved_draft_keeps_its_description(cx: &mut TestAppContext) {
    assert_an_edit_onto_a_saved_draft_takes_it(cx, false, true).await;
}

#[gpui::test]
async fn a_destination_edited_onto_a_saved_draft_keeps_its_description(cx: &mut TestAppContext) {
    assert_an_edit_onto_a_saved_draft_takes_it(cx, true, true).await;
}

/// Asserts that the draft store on disk and Recover drafts each hold exactly `expected`,
/// every key once, with the saves queued so far landed.
async fn assert_kept(
    app: &Entity<GitTurtle>,
    panel: &Entity<Panel>,
    expected: &[(String, String, String, bool)],
    when: &str,
    cx: &mut VisualTestContext,
) {
    settle_panel(app, cx).await;
    let mut expected = expected.to_vec();
    expected.sort();
    assert_eq!(
        by_key(&drafts::load().expect("the draft store")),
        expected,
        "{when}: the draft store"
    );
    assert_eq!(
        panel.read_with(cx, |panel, _| by_key(&panel.saved)),
        expected,
        "{when}: Recover drafts lists each draft once"
    );
}

/// A window on an empty repository whose draft store holds `stored`, and a new panel over
/// it for `destination` with `head` as its branch, open at 13 pt in a 1,480 × 973 window
/// with New pull request chosen by a click. Its requests are answered from the script.
async fn keyed_form<'a>(
    cx: &'a mut TestAppContext,
    destination: &str,
    head: &str,
    stored: &[Draft],
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    Entity<Panel>,
    github::Scripted,
    &'a mut VisualTestContext,
) {
    use crate::tags::tests::draw;
    let (fixture, app, cx) = repository_window(cx);
    for draft in stored {
        drafts::save(draft.clone()).expect("the draft store");
    }
    let script = github::Scripted::default();
    let scripted = script.clone();
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let panel = cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        let panel = cx.new(|cx| Panel::new(app.downgrade(), repo, head.into(), window, cx));
        panel.update(cx, |panel, cx| {
            panel.scripted = Some(scripted);
            panel.account = Some(github::Scripted::LOGIN.into());
            panel.notice = None;
            panel
                .destination
                .update(cx, |input, cx| input.set_value(destination, window, cx));
            panel.close(window, cx);
        });
        panel
    });
    cx.simulate_resize(size(px(1480.), px(973.)));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    draw(cx);
    // An active window, as one typed in is: an inactive one reports no field left.
    cx.update(|window, cx| {
        window.activate_window();
        app.update(cx, |app, cx| app.open_github(window, cx))
    });
    settle_panel(&app, cx).await;
    draw(cx);
    click_in_body(&app, "github-create", cx).await;
    assert!(
        panel.read_with(cx, |panel, _| panel.create),
        "New pull request opens the form"
    );
    (fixture, app, panel, script, cx)
}

/// A field of the form that names its draft's key.
#[derive(Clone, Copy, Debug)]
enum Names {
    Destination,
    Head,
}

/// Types `text` at the end of what `field` holds, after `erased` Backspaces there, each
/// one keystroke of the view's own: focus stays in the field.
fn retype(
    panel: &Entity<Panel>,
    field: Names,
    erased: usize,
    text: &str,
    cx: &mut VisualTestContext,
) {
    use crate::tags::tests::draw;
    cx.update(|window, cx| {
        let panel = panel.read(cx);
        let field = match field {
            Names::Destination => &panel.destination,
            Names::Head => &panel.head,
        };
        field.read(cx).focus_handle(cx).focus(window, cx)
    });
    draw(cx);
    cx.simulate_keystrokes("end");
    for _ in 0..erased {
        cx.simulate_keystrokes("backspace");
    }
    cx.simulate_input(text);
    draw(cx);
}

/// Types `text` into the form's title, at its end, and leaves focus there.
fn title_typed(panel: &Entity<Panel>, text: &str, cx: &mut VisualTestContext) {
    use crate::tags::tests::draw;
    cx.update(|window, cx| {
        let title = panel.read(cx).title.read(cx).focus_handle(cx);
        title.focus(window, cx)
    });
    draw(cx);
    cx.simulate_keystrokes("end");
    cx.simulate_input(text);
    draw(cx);
}

/// Focus leaves the field it is in for the form's title, as a click on the title takes
/// it, and the frames and saves that follow land: an edit of the field has settled.
async fn leave_for_title(
    app: &Entity<GitTurtle>,
    panel: &Entity<Panel>,
    cx: &mut VisualTestContext,
) {
    title_typed(panel, "", cx);
    settle_panel(app, cx).await;
    crate::tags::tests::draw(cx);
}

/// Route (a): a name typed through another draft's key takes nothing there and saves
/// nothing there. With drafts saved for a short name and for a longer one that begins with
/// it, an empty form whose `field` is typed to the longer one, a key at a time, passes
/// through the shorter one's key with nothing taken; the quiet period then passes with
/// focus still in the field and nothing is saved; and once the field is left the form
/// shows the longer one's draft whole, and says it restored it. The store and Recover
/// drafts hold both drafts as they were throughout, each once. At the shorter name the
/// form took that draft, at the longer one, no longer empty, it took nothing, and the
/// save that followed wrote the shorter one's text over the longer one's draft.
async fn assert_a_name_typed_through_a_drafts_key_takes_nothing_there(
    cx: &mut TestAppContext,
    field: Names,
) {
    use crate::tags::tests::draw;
    let (destination, head, short, long, stored) = match field {
        Names::Head => (
            "acme/app",
            "",
            "fix",
            "fix-2",
            [keyed("acme/app", "fix"), keyed("acme/app", "fix-2")],
        ),
        Names::Destination => (
            "",
            "fix",
            "acme/app",
            "acme/app-web",
            [keyed("acme/app", "fix"), keyed("acme/app-web", "fix")],
        ),
    };
    let longer = match field {
        Names::Head => shows("acme/app", "fix-2"),
        Names::Destination => shows("acme/app-web", "fix"),
    };
    let all = by_key(&stored);
    let (_fixture, app, panel, _script, cx) = keyed_form(cx, destination, head, &stored).await;
    let empty = (String::new(), String::new(), true);
    assert_eq!(form(&panel, cx), empty, "the form opens empty");
    retype(&panel, field, 0, short, cx);
    settle_panel(&app, cx).await;
    draw(cx);
    assert_eq!(
        form(&panel, cx),
        empty,
        "{field:?} typed as far as {short}: the form takes nothing of that key's draft"
    );
    retype(&panel, field, 0, &long[short.len()..], cx);
    cx.executor().advance_clock(DRAFT_QUIET_PERIOD * 2);
    settle_panel(&app, cx).await;
    draw(cx);
    assert_eq!(
        form(&panel, cx),
        empty,
        "{field:?} typed to {long}, focus still in it: nothing is taken yet"
    );
    assert_kept(&app, &panel, &all, "typed, the quiet period over", cx).await;
    leave_for_title(&app, &panel, cx).await;
    assert_eq!(
        form(&panel, cx),
        longer,
        "{field:?} left at {long}: the form shows that key's draft whole"
    );
    assert_eq!(status(&panel, cx), "Draft restored locally", "{field:?}");
    assert_kept(&app, &panel, &all, "the field left", cx).await;
    // Pull requests saves what the form holds.
    click_in_body(&app, "github-create-back", cx).await;
    assert_kept(&app, &panel, &all, "after Pull requests", cx).await;
}

#[gpui::test]
async fn a_head_typed_through_a_drafts_key_takes_nothing_there(cx: &mut TestAppContext) {
    assert_a_name_typed_through_a_drafts_key_takes_nothing_there(cx, Names::Head).await;
}

#[gpui::test]
async fn a_destination_typed_through_a_drafts_key_takes_nothing_there(cx: &mut TestAppContext) {
    assert_a_name_typed_through_a_drafts_key_takes_nothing_there(cx, Names::Destination).await;
}

/// Route (b), and back and forth: a form that opened on one head's saved draft and has
/// its head edited to another's shows the other's draft whole, and edited back shows the
/// first one's again, three times over, the store and Recover drafts holding both drafts
/// as they were each time. Text then typed into the title under the second head is that
/// head's: it is saved under that key as the head is edited away, the first head's draft
/// comes back as it was, and the second head shows what was typed. A saved copy counted
/// only as the form opened, so nothing was taken at the second head and the first head's
/// text was saved over the second one's draft.
#[gpui::test]
async fn a_head_edited_between_two_drafts_shows_each_whole(cx: &mut TestAppContext) {
    let stored = [keyed("acme/app", "alpha"), keyed("acme/app", "beta")];
    let all = by_key(&stored);
    let (_fixture, app, panel, _script, cx) = keyed_form(cx, "acme/app", "alpha", &stored).await;
    let (alpha, beta) = (shows("acme/app", "alpha"), shows("acme/app", "beta"));
    assert_eq!(form(&panel, cx), alpha, "the form opens on alpha's draft");
    assert_eq!(status(&panel, cx), "Draft restored locally", "as it opens");
    for turn in 0..3 {
        retype(&panel, Names::Head, "alpha".len(), "beta", cx);
        leave_for_title(&app, &panel, cx).await;
        assert_eq!(form(&panel, cx), beta, "turn {turn}: beta's draft, whole");
        assert_eq!(status(&panel, cx), "Draft restored locally", "turn {turn}");
        assert_kept(&app, &panel, &all, &format!("turn {turn}, at beta"), cx).await;
        retype(&panel, Names::Head, "beta".len(), "alpha", cx);
        leave_for_title(&app, &panel, cx).await;
        assert_eq!(form(&panel, cx), alpha, "turn {turn}: alpha's draft, whole");
        assert_kept(&app, &panel, &all, &format!("turn {turn}, at alpha"), cx).await;
    }
    retype(&panel, Names::Head, "alpha".len(), "beta", cx);
    title_typed(&panel, " and more", cx);
    assert_ne!(status(&panel, cx), "Draft restored locally", "edited");
    let edited = (format!("{} and more", beta.0), beta.1.clone(), beta.2);
    assert_eq!(form(&panel, cx), edited, "typed under beta");
    retype(&panel, Names::Head, "beta".len(), "alpha", cx);
    leave_for_title(&app, &panel, cx).await;
    assert_eq!(form(&panel, cx), alpha, "alpha's draft is as it was");
    let kept = [
        under("acme/app", "alpha", alpha),
        under("acme/app", "beta", edited.clone()),
    ];
    assert_kept(&app, &panel, &kept, "beta edited, back at alpha", cx).await;
    retype(&panel, Names::Head, "alpha".len(), "beta", cx);
    leave_for_title(&app, &panel, cx).await;
    assert_eq!(
        form(&panel, cx),
        edited,
        "beta shows what was typed under it"
    );
    click_in_body(&app, "github-create-back", cx).await;
    assert_kept(&app, &panel, &kept, "after Pull requests", cx).await;
}

/// Route (c): a form that holds a title and no description, its head edited onto one with
/// a saved title and description, shows that draft whole, and the title it held is saved
/// under the head it was typed for. The form became its own title over the other draft's
/// description and was saved so under the other head, whose title was gone.
#[gpui::test]
async fn a_titled_form_edited_onto_a_draft_shows_that_draft_whole(cx: &mut TestAppContext) {
    let stored = [keyed("acme/app", "beta")];
    let (_fixture, app, panel, _script, cx) = keyed_form(cx, "acme/app", "alpha", &stored).await;
    assert_eq!(form(&panel, cx), (String::new(), String::new(), true));
    title_typed(&panel, "Typed title", cx);
    let beta = shows("acme/app", "beta");
    let kept = [
        under(
            "acme/app",
            "alpha",
            ("Typed title".into(), String::new(), true),
        ),
        under("acme/app", "beta", beta.clone()),
    ];
    // The edit's first keystroke saves the title under the head it was typed for, with
    // no quiet period waited out and the field not yet left.
    retype(&panel, Names::Head, 0, "-", cx);
    assert_kept(&app, &panel, &kept, "one keystroke into the edit", cx).await;
    retype(&panel, Names::Head, "alpha-".len(), "beta", cx);
    leave_for_title(&app, &panel, cx).await;
    assert_eq!(
        form(&panel, cx),
        beta,
        "the form is never filled from two drafts"
    );
    assert_eq!(status(&panel, cx), "Draft restored locally");
    assert_kept(&app, &panel, &kept, "the head left at beta", cx).await;
    click_in_body(&app, "github-create-back", cx).await;
    assert_kept(&app, &panel, &kept, "after Pull requests", cx).await;
}

/// The review step shows exactly what the form shows: with the head typed onto a saved
/// draft's and Review submission… clicked from there, the click itself settling the
/// edit, the confirmation holds that draft's title, description and Ready for that head,
/// which is what the form shows. It reviewed the form's own title over the other draft's
/// description.
#[gpui::test]
async fn a_review_after_a_head_edit_shows_what_the_form_shows(cx: &mut TestAppContext) {
    let stored = [keyed("acme/app", "beta")];
    let (_fixture, app, panel, script, cx) = keyed_form(cx, "acme/app", "alpha", &stored).await;
    title_typed(&panel, "Typed title", cx);
    retype(&panel, Names::Head, "alpha".len(), "beta", cx);
    script.answer(200, format!(r#"{{"sha":"{}"}}"#, "1".repeat(40)));
    script.answer(200, format!(r#"{{"sha":"{}"}}"#, "2".repeat(40)));
    click_in_body(&app, "github-review-submit", cx).await;
    let reviewed = panel.read_with(cx, |panel, _| match &panel.confirm {
        Some(Confirmation {
            action: Action::Create(pull),
            ..
        }) => Some((
            pull.head.clone(),
            (pull.title.clone(), pull.body.clone(), pull.draft),
        )),
        _ => None,
    });
    let beta = shows("acme/app", "beta");
    assert_eq!(
        reviewed,
        Some(("beta".to_string(), beta.clone())),
        "the creation reviewed: {:?}",
        panel.read_with(cx, |panel, _| panel.error.clone())
    );
    assert_eq!(form(&panel, cx), beta, "the form shows what is reviewed");
    assert_eq!(
        status(&panel, cx),
        "Draft restored locally",
        "the review saves nothing of a draft just restored"
    );
    assert_eq!(script.asked("POST", "/pulls"), 0, "nothing is sent");
}

/// Text that has no key takes no other draft's place: typed while the destination names
/// no repository it is saved nowhere, and with the destination then typed onto a
/// repository that has a draft saved for the form's head and base, the form keeps what
/// was typed, the saved draft stays in the store and in Recover drafts, and the status
/// says the text is not saved and why. The form took the saved description under the
/// typed title, and that was saved over the saved draft.
#[gpui::test]
async fn text_typed_with_no_key_takes_no_saved_drafts_place(cx: &mut TestAppContext) {
    let stored = [keyed("acme/app", "fix")];
    let all = by_key(&stored);
    let (_fixture, app, panel, _script, cx) = keyed_form(cx, "", "fix", &stored).await;
    title_typed(&panel, "Typed title", cx);
    retype(&panel, Names::Destination, 0, "acme/app", cx);
    leave_for_title(&app, &panel, cx).await;
    let typed = ("Typed title".to_string(), String::new(), true);
    assert_eq!(form(&panel, cx), typed, "the form keeps what was typed");
    assert_eq!(status(&panel, cx), DRAFT_HELD);
    assert_kept(&app, &panel, &all, "the destination left", cx).await;
    click_in_body(&app, "github-create-back", cx).await;
    assert_kept(&app, &panel, &all, "after Pull requests", cx).await;
    click_in_body(&app, "github-create", cx).await;
    assert_eq!(
        form(&panel, cx),
        typed,
        "the form still holds what was typed"
    );
    // Discarded in Recover drafts, the saved draft gives its key up to the form's text.
    let saved = panel.read_with(cx, |panel, _| panel.saved[0].clone());
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.discard_draft(saved, window, cx)));
    for _ in 0..2 {
        settle_panel(&app, cx).await;
        crate::tags::tests::draw(cx);
    }
    let kept = [under("acme/app", "fix", typed.clone())];
    assert_kept(&app, &panel, &kept, "the saved draft discarded", cx).await;
    assert_eq!(form(&panel, cx), typed);
}

/// The saved drafts' read follows the same rule: a form opened before they are read, a
/// title typed into it meanwhile and saved nowhere yet, keeps that title as the read
/// lands with a draft saved for its key, which stays in the store and in Recover drafts.
/// The form took the saved description under the typed title.
#[gpui::test]
async fn text_typed_before_the_drafts_are_read_takes_no_saved_drafts_place(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, cx) = stored_panel(cx, "fixture/repo", "feature");
    let reading = app.read_with(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
    draw(cx);
    let create = whole_in_body(cx, "github-create", "New pull request");
    cx.simulate_click(create.center(), Modifiers::none());
    draw(cx);
    assert!(panel.read_with(cx, |panel, _| panel.create && panel.saved.is_empty()));
    title_typed(&panel, "Typed title", cx);
    drop(reading);
    for _ in 0..2 {
        settle_panel(&app, cx).await;
        draw(cx);
    }
    let typed = ("Typed title".to_string(), String::new(), true);
    assert_eq!(form(&panel, cx), typed, "the form keeps what was typed");
    assert_eq!(status(&panel, cx), DRAFT_HELD);
    assert_one_creation_saved(&panel, &stored_form(), "the read landed", cx);
}

/// What [`held_form`] types into the form, as [`form`] gives it.
fn held_text() -> (String, String, bool) {
    ("Typed title".into(), "Typed description".into(), true)
}

/// The one creation draft [`held_form`]'s store holds, as [`by_key`] gives it.
fn held_out() -> Vec<(String, String, String, bool)> {
    by_key(&[keyed("acme/app", "fix")])
}

/// A form whose text is saved nowhere: with a draft stored for `fix` onto `main` in
/// `acme/app`, and `beside` it, the form opens with no destination, a title and a
/// description are typed into it, and the destination is typed to `acme/app` and left.
/// The form keeps what was typed, the store keeps its draft, and the status says that
/// the text is not saved and that keeping the window open keeps it ([`assert_held`]).
async fn held_form(
    cx: &mut TestAppContext,
    beside: Option<Draft>,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    Entity<Panel>,
    github::Scripted,
    &mut VisualTestContext,
) {
    use crate::tags::tests::draw;
    let stored: Vec<_> = [keyed("acme/app", "fix")]
        .into_iter()
        .chain(beside)
        .collect();
    let (fixture, app, panel, script, cx) = keyed_form(cx, "", "fix", &stored).await;
    let (title, description, _) = held_text();
    title_typed(&panel, &title, cx);
    cx.update(|window, cx| {
        let field = panel.read(cx).body.read(cx).focus_handle(cx);
        field.focus(window, cx)
    });
    draw(cx);
    cx.simulate_input(&description);
    draw(cx);
    retype(&panel, Names::Destination, 0, "acme/app", cx);
    leave_for_title(&app, &panel, cx).await;
    assert_held(&app, &panel, "the destination left", cx).await;
    (fixture, app, panel, script, cx)
}

/// Asserts that the form is shown holding [`held_text`] whole, that its status says the
/// text is not saved, and that the store and Recover drafts hold the stored draft alone,
/// as it was.
async fn assert_held(
    app: &Entity<GitTurtle>,
    panel: &Entity<Panel>,
    when: &str,
    cx: &mut VisualTestContext,
) {
    assert!(
        panel.read_with(cx, |panel, _| panel.create),
        "{when}: the form is shown"
    );
    assert_eq!(form(panel, cx), held_text(), "{when}: the form, whole");
    assert_eq!(status(panel, cx), DRAFT_HELD, "{when}: the status");
    assert_kept(app, panel, &held_out(), when, cx).await;
}

/// The form is left and a pull request opened, each press a click answered from the
/// script: Pull requests shows the list, Refresh PRs lists pull request 7 and its row
/// opens it, which gives the description's field to its review.
async fn open_seven_from_the_form(
    app: &Entity<GitTurtle>,
    panel: &Entity<Panel>,
    script: &github::Scripted,
    cx: &mut VisualTestContext,
) {
    click_in_body(app, "github-create-back", cx).await;
    assert!(
        panel.read_with(cx, |panel, _| !panel.create),
        "Pull requests shows the list"
    );
    let listed = serde_json::json!([listed_pull(7, "fixture:feature", "main")]);
    script.answer(200, listed.to_string());
    click_in_body(app, "github-refresh", cx).await;
    answer_opening(script);
    click_in_body(app, "github-pr-7", cx).await;
    assert_eq!(
        panel.read_with(cx, |panel, _| panel.pull.as_ref().map(|pull| pull.number)),
        Some(7),
        "pull request 7 is open: {:?}",
        panel.read_with(cx, |panel, _| panel.error.clone())
    );
}

/// What the description's field holds, the form's or an open pull request's review's.
fn shared_field(panel: &Entity<Panel>, cx: &mut VisualTestContext) -> String {
    panel.read_with(cx, |panel, cx| panel.body.read(cx).value().to_string())
}

/// Text the form holds unsaved is not lost while the window lives: with the status
/// saying that keeping the window open keeps it, Pull requests, Refresh PRs and a pull
/// request's opening, which empties the field the description shares, are followed by
/// New pull request, and the form holds the title, the description and Draft as they
/// were typed, its status says again that they are not saved, and the store holds its
/// one draft as it was. The form came back with its title and no description, which was
/// nowhere.
#[gpui::test]
async fn text_held_unsaved_outlasts_a_pull_request_opened_in_between(cx: &mut TestAppContext) {
    let (_fixture, app, panel, script, cx) = held_form(cx, None).await;
    open_seven_from_the_form(&app, &panel, &script, cx).await;
    assert_eq!(shared_field(&panel, cx), "", "the review has no text yet");
    assert_kept(&app, &panel, &held_out(), "the pull request open", cx).await;
    click_in_body(&app, "github-create", cx).await;
    assert_held(&app, &panel, "back in the form", cx).await;
}

/// The same with a review's saved text taking the description's place: the opened pull
/// request's review is restored into the shared field, and New pull request gives the
/// form its own text back, none of the review's, whose draft stays as it was.
#[gpui::test]
async fn text_held_unsaved_outlasts_a_review_taking_its_place(cx: &mut TestAppContext) {
    let review = Draft::Review(ReviewDraft {
        pull: listed_pull(7, "fixture:feature", "main")
            .capture(Repository::parse("acme/app").unwrap()),
        body: "Review text".into(),
        event: ReviewEvent::Comment,
        comments: vec![],
        composing: None,
        discussion: true,
    });
    let (_fixture, app, panel, script, cx) = held_form(cx, Some(review)).await;
    open_seven_from_the_form(&app, &panel, &script, cx).await;
    assert_eq!(
        shared_field(&panel, cx),
        "Review text",
        "the review's text takes the description's place"
    );
    click_in_body(&app, "github-create", cx).await;
    assert_held(&app, &panel, "back in the form", cx).await;
    let reviews: Vec<_> = drafts::load()
        .expect("the draft store")
        .iter()
        .filter(|draft| matches!(draft, Draft::Review(_)))
        .map(|draft| draft.text().to_string())
        .collect();
    assert_eq!(
        reviews,
        ["Review text"],
        "the review's draft stays as it was"
    );
}

/// The panel is closed and `app` opens it again.
async fn close_and_open(
    app: &Entity<GitTurtle>,
    panel: &Entity<Panel>,
    cx: &mut VisualTestContext,
) {
    use crate::tags::tests::draw;
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(app, cx).await;
    draw(cx);
    assert!(panel.read_with(cx, |panel, _| panel.closed), "closed");
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
    settle_panel(app, cx).await;
    draw(cx);
    assert!(panel.read_with(cx, |panel, _| !panel.closed), "open again");
}

/// The same with the panel closed and opened again, on the form and then on the pull
/// request opened in between: the panel reopens on the form whole, its status as it
/// was, and what it keeps of the form while a pull request is shown outlasts its close.
#[gpui::test]
async fn text_held_unsaved_outlasts_the_panel_closed_and_opened_again(cx: &mut TestAppContext) {
    let (_fixture, app, panel, script, cx) = held_form(cx, None).await;
    close_and_open(&app, &panel, cx).await;
    assert_held(&app, &panel, "the panel reopened on the form", cx).await;
    open_seven_from_the_form(&app, &panel, &script, cx).await;
    close_and_open(&app, &panel, cx).await;
    assert_eq!(
        panel.read_with(cx, |panel, _| panel.pull.as_ref().map(|pull| pull.number)),
        Some(7),
        "the panel reopens on the pull request"
    );
    assert_kept(
        &app,
        &panel,
        &held_out(),
        "reopened on the pull request",
        cx,
    )
    .await;
    click_in_body(&app, "github-create", cx).await;
    assert_held(&app, &panel, "back in the form", cx).await;
}

/// A closed panel whose form holds text saved nowhere outlasts the warm cache's bound:
/// with nine other panels closed after it, one more than the cache keeps, the same panel
/// opens again on the form whole, its status as it was. The oldest closed panel went
/// with the ninth, and the next opening built a new, empty one in the same window.
#[gpui::test]
async fn text_held_unsaved_outlasts_the_warm_caches_bound(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, _script, cx) = held_form(cx, None).await;
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    draw(cx);
    let kept = cx.update(|_, cx| {
        let warm = cx.default_global::<WarmPanels>();
        for other in 0..9 {
            warm.retain(WarmPanel {
                owner: app.entity_id(),
                worktree: format!("/another/worktree/{other}").into(),
                panel: panel.clone(),
                bytes: 0,
                unsaved: false,
            });
        }
        warm.0.len()
    });
    assert_eq!(kept, 8, "the cache keeps eight panels");
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
    settle_panel(&app, cx).await;
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| !panel.closed),
        "the panel that holds the text opens again"
    );
    assert_held(&app, &panel, "the panel reopened", cx).await;
}

/// Held text gains its key once the draft that held it is discarded, and is then saved
/// whole: discarded in Recover drafts while a pull request is shown, the saved draft is
/// gone from the store, and New pull request opens the form on the title and the
/// description as they were typed and saves them under the key its fields name.
#[gpui::test]
async fn text_held_unsaved_is_saved_once_the_other_draft_is_discarded(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = held_form(cx, None).await;
    open_seven_from_the_form(&app, &panel, &script, cx).await;
    let saved = panel.read_with(cx, |panel, _| panel.saved[0].clone());
    assert_eq!(by_key(std::slice::from_ref(&saved)), held_out());
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.discard_draft(saved, window, cx)));
    for _ in 0..2 {
        settle_panel(&app, cx).await;
        draw(cx);
    }
    assert_kept(&app, &panel, &[], "the saved draft discarded", cx).await;
    click_in_body(&app, "github-create", cx).await;
    assert_eq!(form(&panel, cx), held_text(), "the form, whole");
    let kept = [under("acme/app", "fix", held_text())];
    assert_kept(&app, &panel, &kept, "back in the form", cx).await;
    assert_eq!(status(&panel, cx), "Draft saved locally");
}

/// A creation confirmed from held text uses up no draft but its own, which is the text
/// that was sent and nothing in the store: after a pull request opened in between, the
/// review step shows the title and the description as they were typed, for the
/// destination, head and base the form names; once the answer names the pull request,
/// the draft saved for that key, never sent, is still in the store and in Recover drafts
/// as it was, and New pull request opens on it whole, the sent text gone with its
/// creation.
#[gpui::test]
async fn a_creation_confirmed_from_text_held_unsaved_uses_up_no_saved_draft(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = held_form(cx, None).await;
    open_seven_from_the_form(&app, &panel, &script, cx).await;
    click_in_body(&app, "github-create", cx).await;
    // The head's and the base's commits, which the review step reads and Send reads again.
    let identities = |script: &github::Scripted| {
        script.answer(200, format!(r#"{{"sha":"{}"}}"#, "1".repeat(40)));
        script.answer(200, format!(r#"{{"sha":"{}"}}"#, "2".repeat(40)));
    };
    identities(&script);
    click_in_body(&app, "github-review-submit", cx).await;
    let reviewed = panel.read_with(cx, |panel, _| match &panel.confirm {
        Some(Confirmation {
            action: Action::Create(pull),
            ..
        }) => Some((
            Draft::Pull(pull.clone()).key(),
            (pull.title.clone(), pull.body.clone(), pull.draft),
        )),
        _ => None,
    });
    assert_eq!(
        reviewed,
        Some(("create:acme/app:fix:main".to_string(), held_text())),
        "the creation reviewed: {:?}",
        panel.read_with(cx, |panel, _| panel.error.clone())
    );
    identities(&script);
    script.answer(201, r#"{"number":203}"#);
    let send = whole_in_body(cx, "github-confirm-send", "Send to GitHub");
    cx.simulate_click(send.center(), Modifiers::none());
    for _ in 0..2 {
        settle_panel(&app, cx).await;
        draw(cx);
    }
    assert_eq!(
        script.asked("POST", "/pulls"),
        1,
        "one creation was sent: {:?}",
        panel.read_with(cx, |panel, _| panel.error.clone())
    );
    assert_eq!(
        panel
            .read_with(cx, |panel, _| panel.notice.clone())
            .as_deref(),
        Some("Pull request #203 created. Refresh PRs to open it.")
    );
    assert_kept(&app, &panel, &held_out(), "the creation confirmed", cx).await;
    click_in_body(&app, "github-create", cx).await;
    assert_eq!(
        form(&panel, cx),
        shows("acme/app", "fix"),
        "the form opens on the draft saved for its key, the sent text gone"
    );
    assert_eq!(status(&panel, cx), "Draft restored locally");
    assert_kept(&app, &panel, &held_out(), "back in the form", cx).await;
}

/// The draft [`creation_panel`]'s form holds, as [`form`] gives one.
fn sent_form() -> (String, String, bool) {
    (
        "Keep the review's place".into(),
        "Typed description".into(),
        true,
    )
}

/// What a creation's end leaves of its draft, once the saves it queued have landed: the
/// New pull request form, chosen again by a click where the end closed it, then the
/// creation drafts of the store on disk and of Recover drafts, each as [`form`] gives one.
async fn left_of_the_draft(
    app: &Entity<GitTurtle>,
    panel: &Entity<Panel>,
    cx: &mut VisualTestContext,
) -> [Vec<(String, String, bool)>; 3] {
    use crate::tags::tests::draw;
    for _ in 0..2 {
        settle_panel(app, cx).await;
        draw(cx);
    }
    if !panel.read_with(cx, |panel, _| panel.create) {
        click_in_body(app, "github-create", cx).await;
        settle_panel(app, cx).await;
        draw(cx);
    }
    assert!(
        panel.read_with(cx, |panel, _| panel.create),
        "New pull request opens the form"
    );
    [
        vec![form(panel, cx)],
        creations(&drafts::load().expect("the draft store")),
        panel.read_with(cx, |panel, _| creations(&panel.saved)),
    ]
}

/// A creation GitHub confirms uses up its draft: once the answer names the pull request,
/// by the whole pull request or by its number alone (`answer`), New pull request opens
/// the form empty for that head and base, the store on disk holds the draft no more and
/// Recover drafts no longer counts it; the notice names the pull request and says nothing
/// of a draft. The form reopened on the title and the description just sent, the store
/// and Recover drafts still holding them, and sending them again could only be refused.
async fn assert_a_confirmed_creation_uses_up_its_draft(cx: &mut TestAppContext, answer: &str) {
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    let at = (13, 1480., 973.);
    send_creation(&app, &panel, &script, at, (201, answer), cx).await;
    let notice = panel
        .read_with(cx, |panel, _| panel.notice.clone())
        .expect("the creation's notice");
    assert!(
        notice.contains("ull request #203 created.") && !notice.contains("draft remains"),
        "the notice names the pull request and no draft: {notice}"
    );
    let counted = panel.read_with(cx, |panel, _| panel.saved.len());
    let [form, stored, listed] = left_of_the_draft(&app, &panel, cx).await;
    assert_eq!(
        (counted, form, stored, listed),
        (
            0,
            vec![(String::new(), String::new(), true)],
            Vec::new(),
            Vec::new()
        ),
        "what Recover drafts counts as the creation lands, then the reopened form, the \
         draft store and Recover drafts"
    );
    assert_eq!(script.asked("POST", "/pulls"), 1, "one creation was sent");
}

#[gpui::test]
async fn a_confirmed_creation_uses_up_its_draft(cx: &mut TestAppContext) {
    assert_a_confirmed_creation_uses_up_its_draft(cx, &made(true).to_string()).await;
}

#[gpui::test]
async fn a_creation_confirmed_by_its_number_uses_up_its_draft(cx: &mut TestAppContext) {
    assert_a_confirmed_creation_uses_up_its_draft(cx, r#"{"number":203}"#).await;
}

/// A creation that fails keeps its draft whole, whatever the failure: after each of
/// [`FAILED_CREATIONS`], sent from the form the one before left, the form still holds the
/// title and the description, and the store and Recover drafts hold that draft once. An
/// uncertain outcome's text is the person's to send again or to keep.
#[gpui::test]
async fn a_creation_that_fails_keeps_its_draft(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    open_creation(&app, (13, 1480., 973.), cx).await;
    for (kind, status, said) in FAILED_CREATIONS {
        let send = review_failing_creation(&app, &panel, &script, status, cx).await;
        cx.update(|window, cx| send.focus(window, cx));
        draw(cx);
        press_return(cx);
        settle_panel(&app, cx).await;
        draw(cx);
        assert_eq!(
            panel
                .read_with(cx, |panel, _| panel.error.clone())
                .as_deref(),
            Some(said),
            "{kind}"
        );
        let [form, stored, listed] = left_of_the_draft(&app, &panel, cx).await;
        for (kept, held) in [
            (form, "form"),
            (stored, "store"),
            (listed, "Recover drafts"),
        ] {
            assert_eq!(kept, [sent_form()], "{kind}: the {held} keeps the draft");
        }
    }
}

/// A creation refused because its branch already has a pull request keeps its draft
/// whole: nothing was created, and the text is the person's.
#[gpui::test]
async fn a_creation_refused_for_an_existing_pull_request_keeps_its_draft(cx: &mut TestAppContext) {
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows_holding_seven(), "feature");
    let at = (13, 1480., 973.);
    send_creation(&app, &panel, &script, at, (422, github::EXISTS), cx).await;
    assert_eq!(
        panel
            .read_with(cx, |panel, _| panel.error.clone())
            .as_deref(),
        Some(HELD)
    );
    let [form, stored, listed] = left_of_the_draft(&app, &panel, cx).await;
    for (kept, held) in [
        (form, "form"),
        (stored, "store"),
        (listed, "Recover drafts"),
    ] {
        assert_eq!(kept, [sent_form()], "the {held} keeps the draft");
    }
}

/// An accepted creation whose answer could not be read keeps its draft whole: no number
/// confirms what was made, so the text stays with the person, and New pull request
/// opens the form on it.
#[gpui::test]
async fn a_creation_whose_answer_cannot_be_read_keeps_its_draft(cx: &mut TestAppContext) {
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    let at = (13, 1480., 973.);
    send_creation(&app, &panel, &script, at, (201, "<html>"), cx).await;
    assert_eq!(
        panel
            .read_with(cx, |panel, _| panel.notice.clone())
            .as_deref(),
        Some("Pull request created. Refresh PRs to open it.")
    );
    let [form, stored, listed] = left_of_the_draft(&app, &panel, cx).await;
    for (kept, held) in [
        (form, "form"),
        (stored, "store"),
        (listed, "Recover drafts"),
    ] {
        assert_eq!(kept, [sent_form()], "the {held} keeps the draft");
    }
}

/// A confirmed creation takes its own draft and no other: drafts saved for another head,
/// for another base and for another repository, each holding the very title and
/// description that were sent, stay in the store and in Recover drafts.
#[gpui::test]
async fn a_confirmed_creation_leaves_every_other_draft(cx: &mut TestAppContext) {
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    let (title, body, draft) = sent_form();
    let other = |repository: &str, head: &str, base: &str| {
        Draft::Pull(NewPull {
            repository: Repository::parse(repository).unwrap(),
            title: title.clone(),
            body: body.clone(),
            head: head.into(),
            base: base.into(),
            draft,
            expected_head: None,
            expected_base: None,
        })
    };
    let others = [
        other("fixture/repo", "other", "main"),
        other("fixture/repo", "feature", "release"),
        other("fixture/other", "feature", "main"),
    ];
    for draft in others.clone() {
        drafts::save(draft).expect("the draft store");
    }
    let at = (13, 1480., 973.);
    send_creation(
        &app,
        &panel,
        &script,
        at,
        (201, &made(true).to_string()),
        cx,
    )
    .await;
    let [form, _, _] = left_of_the_draft(&app, &panel, cx).await;
    assert_eq!(
        form,
        [(String::new(), String::new(), true)],
        "the form opens empty"
    );
    let keys = |saved: &[Draft]| {
        let mut keys: Vec<_> = saved.iter().map(Draft::key).collect();
        keys.sort();
        keys
    };
    let kept = keys(&others);
    assert_eq!(
        keys(&drafts::load().expect("the draft store")),
        kept,
        "the store keeps every other draft"
    );
    assert_eq!(
        panel.read_with(cx, |panel, _| keys(&panel.saved)),
        kept,
        "Recover drafts keeps every other draft"
    );
}

/// How many times the script was asked to open pull request 7: each opening reads its
/// reviews once.
fn openings(script: &github::Scripted) -> usize {
    script.asked("GET", "/pulls/7/reviews?per_page=100")
}

const HELD: &str = "feature already has pull request #7. Nothing was created.";

const UNTOLD: &str =
    "feature already has a pull request. Nothing was created. Refresh PRs to see it.";

/// The row a refused creation names is the open one from the same head, owner and branch,
/// onto the same base, and where that cannot be told there is none: a fork's same-named
/// branch, another base, a closed row, a head naming no owner and two rows that fit name
/// nothing, since the line must never name another pull request.
#[test]
fn a_refused_creation_names_only_the_row_that_is_certainly_its_pull_request() {
    let new = |head: &str| NewPull {
        repository: Repository::parse("Fixture/repo").unwrap(),
        title: "Title".into(),
        body: String::new(),
        head: head.into(),
        base: "main".into(),
        draft: true,
        expected_head: None,
        expected_base: None,
    };
    let held = |rows: &[PullRequest], head: &str| held_pull(rows, &new(head)).map(|row| row.number);
    let rows = rows_holding_seven();
    assert_eq!(held(&rows, "feature"), Some(7), "the owner's case aside");
    assert_eq!(held(&rows, "fixture:feature"), Some(7));
    assert_eq!(held(&rows, "other:feature"), Some(8), "the fork's own head");
    assert_eq!(
        held(&rows[..2], "feature"),
        None,
        "a fork's branch and another base"
    );
    assert_eq!(held(&rows, "feat"), None);
    let mut closed = rows.clone();
    closed[2].state = "closed".into();
    assert_eq!(held(&closed, "feature"), None, "a closed row");
    let mut unnamed = rows.clone();
    unnamed[2].head.label = String::new();
    assert_eq!(held(&unnamed, "feature"), None, "a head naming no owner");
    let mut twice = rows;
    twice.push(listed_pull(10, "fixture:feature", "main"));
    assert_eq!(held(&twice, "feature"), None, "two rows that fit");
}

/// A creation GitHub refuses because its head branch already has a pull request says so by
/// the control that sent, from the head the form captured, with the number of the pull
/// request the loaded list holds and one action, Open #7: the line and the action are drawn
/// whole in the body's view at `at`, though Send stood at the form's foot, the form stays
/// open with what was typed, its draft kept, and nothing is requested until the action's
/// press, which opens the pull request as a press on its row does. The refusal once read
/// "GitHub rejected the reviewed target or content…", on a line above the body's top.
async fn assert_refused_creation_names_its_pull_request(
    cx: &mut TestAppContext,
    at: (u8, f32, f32),
) {
    use crate::tags::tests::draw;
    let name = format!("{} pt in {} × {}", at.0, at.1, at.2);
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows_holding_seven(), "feature");
    send_creation(&app, &panel, &script, at, (422, github::EXISTS), cx).await;
    panel.read_with(cx, |panel, cx| {
        assert_eq!(panel.error.as_deref(), Some(HELD), "{name}");
        assert!(
            panel.create && panel.confirm.is_none() && !panel.pending,
            "{name}: the form stays open"
        );
        assert_eq!(
            panel.title.read(cx).value().as_ref(),
            "Keep the review's place"
        );
        assert_eq!(panel.body.read(cx).value().as_ref(), "Typed description");
        assert!(
            panel
                .saved
                .iter()
                .any(|draft| matches!(draft, Draft::Pull(pull) if pull.head == "feature")),
            "{name}: the draft is kept"
        );
        assert_eq!(panel.rows.len(), 3, "{name}: the list is as it was");
    });
    assert_eq!(
        script.requests.lock().unwrap().len(),
        5,
        "{name}: nothing was looked up or refreshed for the line"
    );
    let line = whole_in_body(cx, "github-error", &name);
    let action = whole_in_body(cx, "github-open-existing", &name);
    assert!(
        action.left() >= line.right() || action.top() >= line.bottom(),
        "{name}: the action {action:?} stands beside or below the words {line:?}"
    );
    assert!(
        whole_in_body(cx, "github-create-fields", &name).top() >= line.bottom(),
        "{name}: the form is drawn below the line"
    );

    answer_opening(&script);
    cx.simulate_click(action.center(), Modifiers::none());
    settle_panel(&app, cx).await;
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert_eq!(
            panel.pull.as_ref().map(|pull| pull.number),
            Some(7),
            "{name}: the action opens the pull request: {:?}",
            panel.error
        );
        assert!(!panel.create && !panel.pending, "{name}");
    });
    assert_eq!(openings(&script), 1, "{name}: opened once");
    assert_eq!(script.asked("POST", "/pulls"), 1, "{name}: sent once");
    assert!(cx.debug_bounds("github-open-existing").is_none(), "{name}");
}

#[gpui::test]
async fn a_refused_creation_names_its_pull_request_at_13_pt_in_a_half_tile(
    cx: &mut TestAppContext,
) {
    assert_refused_creation_names_its_pull_request(cx, (13, 461., 490.)).await;
}

#[gpui::test]
async fn a_refused_creation_names_its_pull_request_at_18_pt_in_a_half_tile(
    cx: &mut TestAppContext,
) {
    assert_refused_creation_names_its_pull_request(cx, (18, 461., 490.)).await;
}

#[gpui::test]
async fn a_refused_creation_names_its_pull_request_at_13_pt_in_a_wide_window(
    cx: &mut TestAppContext,
) {
    assert_refused_creation_names_its_pull_request(cx, (13, 1480., 973.)).await;
}

#[gpui::test]
async fn a_refused_creation_names_its_pull_request_at_18_pt_in_a_wide_window(
    cx: &mut TestAppContext,
) {
    assert_refused_creation_names_its_pull_request(cx, (18, 1480., 973.)).await;
}

/// Where the loaded list cannot tell the pull request, the line names no number and offers
/// no action: it says Refresh PRs shows it, drawn whole at `at`, and no request follows.
async fn assert_refused_creation_names_no_number(
    cx: &mut TestAppContext,
    rows: Vec<PullRequest>,
    listed: Option<&str>,
    at: (u8, f32, f32),
) {
    let name = format!("{} pt in {} × {}", at.0, at.1, at.2);
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows, "feature");
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.listed = listed.map(|listed| Repository::parse(listed).unwrap())
        })
    });
    send_creation(&app, &panel, &script, at, (422, github::EXISTS), cx).await;
    panel.read_with(cx, |panel, _| {
        assert_eq!(panel.error.as_deref(), Some(UNTOLD), "{name}");
        assert!(panel.create && panel.existing.is_none(), "{name}");
    });
    whole_in_body(cx, "github-error", &name);
    assert!(
        cx.debug_bounds("github-open-existing").is_none(),
        "{name}: no action"
    );
    assert_eq!(script.requests.lock().unwrap().len(), 5, "{name}");
}

#[gpui::test]
async fn a_refused_creation_names_no_number_from_a_forks_same_named_branch(
    cx: &mut TestAppContext,
) {
    let rows = rows_holding_seven()[..2].to_vec();
    assert_refused_creation_names_no_number(cx, rows, Some("fixture/repo"), (18, 461., 490.)).await;
}

#[gpui::test]
async fn a_refused_creation_names_no_number_from_a_list_never_loaded(cx: &mut TestAppContext) {
    assert_refused_creation_names_no_number(cx, Vec::new(), None, (13, 1480., 973.)).await;
}

#[gpui::test]
async fn a_refused_creation_names_no_number_from_the_list_of_another_repository(
    cx: &mut TestAppContext,
) {
    let rows = rows_holding_seven();
    assert_refused_creation_names_no_number(cx, rows, Some("fixture/other"), (13, 461., 490.))
        .await;
}

/// Open #7 opens once under the press rules a row's title has: Return held on it, its
/// repeats marked held and, as X11 sends them, as fresh presses, before and after the read
/// lands, start one read and send nothing again.
#[gpui::test]
async fn open_existing_opens_once_under_a_held_return_and_its_repeats(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows_holding_seven(), "feature");
    click_creation(
        &app,
        &panel,
        &script,
        (13, 1480., 973.),
        (422, github::EXISTS),
        cx,
    )
    .await;
    let action = panel
        .read_with(cx, |panel, _| {
            panel.review.buttons.kept("github-open-existing")
        })
        .expect("Open #7");
    cx.update(|window, cx| action.focus(window, cx));
    draw(cx);
    answer_opening(&script);
    let requests = panel.read_with(cx, |panel, _| panel.request_generation);
    let keystroke = gpui::Keystroke::parse("enter").unwrap();
    let down = |held: bool, cx: &mut VisualTestContext| {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
            is_held: held,
            prefer_character_input: false,
        });
        draw(cx);
    };
    let read = app.read_with(cx, |app, _| app.operations.hold());
    down(false, cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.pending),
        "the press starts the read: {:?}, focused {}",
        panel.read_with(cx, |panel, _| panel.error.clone()),
        cx.update(|window, _| action.is_focused(window))
    );
    for held in [true, true, false, false] {
        down(held, cx);
    }
    drop(read);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    draw(cx);
    for held in [true, false] {
        down(held, cx);
    }
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    settle_panel(&app, cx).await;
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert_eq!(panel.pull.as_ref().map(|pull| pull.number), Some(7));
        assert_eq!(
            panel.request_generation,
            requests.wrapping_add(1),
            "one press, one read"
        );
        assert!(!panel.pending && panel.confirm.is_none());
    });
    assert_eq!(openings(&script), 1, "opened once");
    assert_eq!(script.asked("POST", "/pulls"), 1, "nothing was sent again");
}

/// A double-click on Open #7 opens once and sends nothing again.
#[gpui::test]
async fn open_existing_opens_once_under_a_double_click(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows_holding_seven(), "feature");
    send_creation(
        &app,
        &panel,
        &script,
        (13, 1480., 973.),
        (422, github::EXISTS),
        cx,
    )
    .await;
    let action = whole_in_body(cx, "github-open-existing", "13 pt in 1480 × 973");
    answer_opening(&script);
    let requests = panel.read_with(cx, |panel, _| panel.request_generation);
    let read = app.read_with(cx, |app, _| app.operations.hold());
    cx.simulate_click(action.center(), Modifiers::none());
    cx.simulate_click(action.center(), Modifiers::none());
    draw(cx);
    cx.simulate_click(action.center(), Modifiers::none());
    drop(read);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert_eq!(panel.pull.as_ref().map(|pull| pull.number), Some(7));
        assert_eq!(
            panel.request_generation,
            requests.wrapping_add(1),
            "one read"
        );
    });
    assert_eq!(openings(&script), 1, "opened once");
    assert_eq!(script.asked("POST", "/pulls"), 1, "nothing was sent again");
}

/// The numbers of the list's rows, in order.
fn numbers(panel: &Entity<Panel>, cx: &mut VisualTestContext) -> Vec<u64> {
    panel.read_with(cx, |panel, _| {
        panel.rows.iter().map(|row| row.number).collect()
    })
}

/// A creation GitHub accepts shows its pull request from the creation's own answer: the
/// notice names it, a draft as one, its row is first in the list above the listed rows,
/// whole in the list and in the body's view at `at`, and holds focus; nothing is opened and
/// no request follows the send until the person's press on the row, which opens it. It
/// once said "Pull request created. Refresh PRs to open it." over the list as it was.
async fn assert_created_pull_request_is_shown(
    cx: &mut TestAppContext,
    at: (u8, f32, f32),
    draft: bool,
) {
    use crate::tags::tests::draw;
    let name = format!("{} pt in {} × {}", at.0, at.1, at.2);
    let rows = vec![
        listed_pull(7, "fixture:other", "main"),
        listed_pull(6, "fixture:older", "main"),
    ];
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows, "feature");
    send_creation(
        &app,
        &panel,
        &script,
        at,
        (201, &made(draft).to_string()),
        cx,
    )
    .await;
    let said = if draft {
        "Draft pull request #203 created."
    } else {
        "Pull request #203 created."
    };
    panel.read_with(cx, |panel, _| {
        assert_eq!(panel.notice.as_deref(), Some(said), "{name}");
        assert_eq!(panel.error, None, "{name}");
        assert!(
            !panel.create && !panel.pending && panel.pull.is_none() && !panel.created_only,
            "{name}: the list shows and nothing is opened"
        );
    });
    assert_eq!(
        numbers(&panel, cx),
        [203, 7, 6],
        "{name}: first in the list"
    );
    assert_eq!(
        script.requests.lock().unwrap().len(),
        5,
        "{name}: no request follows the send"
    );
    whole_in_body(cx, "github-notice", &name);
    let row = whole_in_body(cx, "github-pr-card-203", &name);
    let title = whole_in_body(cx, "github-pr-203", &name);
    whole_in_body(cx, "github-pr-context-203", &name);
    let list = cx.debug_bounds("github-pr-list").expect("the list");
    assert!(
        row.top() >= list.top() && row.bottom() <= list.bottom(),
        "{name}: the row {row:?} is whole in its list {list:?}"
    );
    if let Some(listed) = cx.debug_bounds("github-pr-card-7") {
        assert!(
            listed.top() >= row.bottom(),
            "{name}: above the listed rows"
        );
    }
    let focus = panel
        .read_with(cx, |panel, _| {
            panel.review.buttons.kept(("github-pr", 203u64))
        })
        .expect("the row's title");
    assert!(
        cx.update(|window, _| focus.is_focused(window)),
        "{name}: the new row holds focus"
    );

    answer_opening_made(&script, draft);
    cx.simulate_click(title.center(), Modifiers::none());
    settle_panel(&app, cx).await;
    draw(cx);
    assert_eq!(
        panel.read_with(cx, |panel, _| panel.pull.as_ref().map(|pull| pull.number)),
        Some(203),
        "{name}: the person's press opens it"
    );
    assert_eq!(script.asked("POST", "/pulls"), 1, "{name}: sent once");
}

#[gpui::test]
async fn a_created_pull_request_is_shown_at_13_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_created_pull_request_is_shown(cx, (13, 461., 490.), true).await;
}

#[gpui::test]
async fn a_created_pull_request_is_shown_at_18_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_created_pull_request_is_shown(cx, (18, 461., 490.), false).await;
}

#[gpui::test]
async fn a_created_pull_request_is_shown_at_13_pt_in_a_wide_window(cx: &mut TestAppContext) {
    assert_created_pull_request_is_shown(cx, (13, 1480., 973.), false).await;
}

#[gpui::test]
async fn a_created_pull_request_is_shown_at_18_pt_in_a_wide_window(cx: &mut TestAppContext) {
    assert_created_pull_request_is_shown(cx, (18, 1480., 973.), true).await;
}

/// A Return held on Send to GitHub sends once and opens nothing once the creation lands
/// and its row takes focus: its repeats, marked held or, as X11 sends them, fresh presses,
/// start no request. Once the key has come up, the person's own Return opens the row.
#[gpui::test]
async fn a_return_held_on_send_opens_nothing_once_the_creation_lands(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let rows = vec![listed_pull(7, "fixture:other", "main")];
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows, "feature");
    let answer = made(true).to_string();
    let at = (13, 1480., 973.);
    let send = review_creation(&app, &panel, &script, at, (201, &answer), true, cx).await;
    cx.update(|window, cx| send.focus(window, cx));
    draw(cx);
    let down = |held: bool, cx: &mut VisualTestContext| {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
            is_held: held,
            prefer_character_input: false,
        });
        draw(cx);
    };
    let sending = app.read_with(cx, |app, _| app.operations.hold());
    down(false, cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.pending),
        "Return sends as it goes down"
    );
    down(true, cx);
    down(false, cx);
    drop(sending);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    draw(cx);
    assert_eq!(numbers(&panel, cx), [203, 7], "the creation landed");
    let sent = panel.read_with(cx, |panel, _| panel.request_generation);
    for held in [true, false, false] {
        down(held, cx);
    }
    settle_panel(&app, cx).await;
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert!(
            panel.pull.is_none() && !panel.pending,
            "the held Return opens nothing"
        );
        assert_eq!(
            panel.request_generation, sent,
            "no request follows the send"
        );
    });
    assert_eq!(script.requests.lock().unwrap().len(), 5);
    assert_eq!(script.asked("POST", "/pulls"), 1, "sent once");

    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
    });
    draw(cx);
    settle_panel(&app, cx).await;
    draw(cx);
    assert_nothing_pressed(&panel, &script, sent, "the Return come up", cx);
    answer_opening_made(&script, true);
    press_return(cx);
    settle_panel(&app, cx).await;
    draw(cx);
    // The person's own Return opens the row, once.
    Landed::Row.assert_pressed_once(&panel, &script, sent, cx);
}

/// A creation sent before the list was ever loaded shows its row alone and says so: the
/// list must not read as the open pull requests, and Refresh PRs, still offered, loads
/// them, one row for each number.
#[gpui::test]
async fn a_creation_into_a_list_never_loaded_says_it_shows_only_the_new_row(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let name = "13 pt in 1480 × 973";
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    let at = (13, 1480., 973.);
    send_creation(
        &app,
        &panel,
        &script,
        at,
        (201, &made(false).to_string()),
        cx,
    )
    .await;
    assert_eq!(numbers(&panel, cx), [203]);
    panel.read_with(cx, |panel, _| {
        assert!(panel.created_only && panel.page == 1 && !panel.has_next);
        assert_eq!(panel.notice.as_deref(), Some("Pull request #203 created."));
    });
    let row = whole_in_body(cx, "github-pr-card-203", name);
    let line = whole_in_body(cx, "github-list-partial", name);
    assert!(line.top() >= row.bottom(), "the line stands under the row");
    assert!(cx.debug_bounds("github-list-empty").is_none());
    let refresh = whole_in_body(cx, "github-refresh", name);

    let listed = serde_json::json!([made(false), listed_pull(7, "fixture:other", "main")]);
    script.answer(200, listed.to_string());
    cx.simulate_click(refresh.center(), Modifiers::none());
    settle_panel(&app, cx).await;
    draw(cx);
    assert_eq!(numbers(&panel, cx), [203, 7], "one row for each number");
    assert!(!panel.read_with(cx, |panel, _| panel.created_only));
    assert!(cx.debug_bounds("github-list-partial").is_none());
}

/// The new row takes the place of a listed row of its number, so the page holds one row
/// for each number and keeps its size, its last row with it.
#[gpui::test]
async fn a_created_row_takes_the_place_of_a_listed_row_of_its_number(cx: &mut TestAppContext) {
    let mut rows: Vec<_> = (1..=github::PAGE_SIZE as u64)
        .rev()
        .map(|number| listed_pull(number, &format!("fixture:branch-{number}"), "main"))
        .collect();
    // A row of the new number, as a page listed while it was being created would hold.
    rows[3].number = 203;
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows, "feature");
    let at = (13, 1480., 973.);
    send_creation(
        &app,
        &panel,
        &script,
        at,
        (201, &made(true).to_string()),
        cx,
    )
    .await;
    let shown = numbers(&panel, cx);
    assert_eq!(shown.len(), github::PAGE_SIZE, "the page keeps its size");
    assert_eq!(shown[0], 203);
    assert_eq!(shown.iter().filter(|number| **number == 203).count(), 1);
    assert_eq!(
        shown.last(),
        Some(&1),
        "its own number's row gave way, not the last"
    );
    panel.read_with(cx, |panel, _| {
        assert_eq!(panel.rows[0].title, "Keep the review's place");
        assert!(!panel.has_next && !panel.created_only);
    });
}

/// A full first page gives up its last row for the new one and offers the next page, which
/// lists that row: Next PR page then shows it once.
#[gpui::test]
async fn a_full_page_gives_its_last_row_to_the_next_page(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let rows: Vec<_> = (1..=github::PAGE_SIZE as u64)
        .rev()
        .map(|number| listed_pull(number, &format!("fixture:branch-{number}"), "main"))
        .collect();
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows, "feature");
    let at = (13, 1480., 973.);
    send_creation(
        &app,
        &panel,
        &script,
        at,
        (201, &made(true).to_string()),
        cx,
    )
    .await;
    let shown = numbers(&panel, cx);
    assert_eq!(shown.len(), github::PAGE_SIZE, "up to 50 PRs");
    assert_eq!((shown[0], shown.last()), (203, Some(&2)));
    assert!(
        panel.read_with(cx, |panel, _| panel.has_next),
        "the next page holds #1"
    );

    let next = serde_json::json!([listed_pull(1, "fixture:branch-1", "main")]);
    script.answer(200, next.to_string());
    let button = cx.debug_bounds("github-next").expect("Next PR page");
    cx.simulate_click(button.center(), Modifiers::none());
    settle_panel(&app, cx).await;
    draw(cx);
    assert_eq!(numbers(&panel, cx), [1], "the row it gave up, once");
    assert_eq!(panel.read_with(cx, |panel, _| panel.page), 2);
    assert_eq!(script.asked("GET", "page=2"), 1);
}

/// With a later page of the list shown, the new row stands alone on page 1 and the list
/// says it shows only that: first on page 2, it would place the newest pull request there.
#[gpui::test]
async fn a_creation_from_a_later_page_shows_the_new_row_alone(cx: &mut TestAppContext) {
    let rows = vec![listed_pull(7, "fixture:other", "main")];
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows, "feature");
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.page = 2));
    let at = (13, 1480., 973.);
    send_creation(
        &app,
        &panel,
        &script,
        at,
        (201, &made(true).to_string()),
        cx,
    )
    .await;
    assert_eq!(numbers(&panel, cx), [203]);
    panel.read_with(cx, |panel, _| {
        assert!(panel.created_only && panel.page == 1 && !panel.has_next);
    });
    whole_in_body(cx, "github-list-partial", "13 pt in 1480 × 973");
}

/// An accepted creation whose answer holds only its number, or nothing that can be read, is
/// still a creation: the notice says so, with the number where it has one, and that Refresh
/// PRs opens it; no failure is shown, the list is as it was and nothing is sent again.
async fn assert_unread_creation_is_still_created(
    cx: &mut TestAppContext,
    answer: &str,
    said: &str,
) {
    let rows = vec![listed_pull(7, "fixture:other", "main")];
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows, "feature");
    send_creation(&app, &panel, &script, (13, 461., 490.), (201, answer), cx).await;
    panel.read_with(cx, |panel, _| {
        assert_eq!(panel.notice.as_deref(), Some(said));
        assert_eq!(panel.error, None, "an accepted creation is no failure");
        assert!(!panel.create && !panel.pending && !panel.created_only);
    });
    assert_eq!(numbers(&panel, cx), [7]);
    whole_in_body(cx, "github-notice", "13 pt in 461 × 490");
    assert_eq!(script.requests.lock().unwrap().len(), 5, "nothing follows");
}

#[gpui::test]
async fn a_creation_answered_with_its_number_alone_names_it(cx: &mut TestAppContext) {
    let said = "Pull request #203 created. Refresh PRs to open it.";
    assert_unread_creation_is_still_created(cx, r#"{"number":203}"#, said).await;
}

#[gpui::test]
async fn a_creation_whose_answer_cannot_be_read_is_still_created(cx: &mut TestAppContext) {
    let said = "Pull request created. Refresh PRs to open it.";
    assert_unread_creation_is_still_created(cx, "<html>", said).await;
}

/// [`creation_panel`]'s panel for `landed`, open at 13 pt in an active 1,480 × 973 window
/// with its creation reviewed and Send to GitHub holding focus, the script holding the
/// answer that gives `landed` focus. Review submission… is pressed by Return or, with `by_click`, by a
/// click, which leaves no Return behind it.
async fn landing_panel(
    cx: &mut TestAppContext,
    landed: Landed,
    by_click: bool,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    Entity<Panel>,
    github::Scripted,
    &mut VisualTestContext,
) {
    let (fixture, app, panel, script, cx) = creation_panel(cx, landed.rows(), "feature");
    let (status, answer) = landed.answer();
    let at = (13, 1480., 973.);
    let send = review_creation(&app, &panel, &script, at, (status, &answer), by_click, cx).await;
    // The active window, as the one a person types in is: an inactive window reports no
    // focus moving in it, and a test window starts as one.
    cx.update(|window, cx| {
        window.activate_window();
        send.focus(window, cx)
    });
    crate::tags::tests::draw(cx);
    assert!(cx.update(|window, _| window.is_window_active()));
    (fixture, app, panel, script, cx)
}

/// Asserts that nothing was pressed since the creation landed: no request of the panel
/// since `sent`, none asked of the script, and nothing opened.
fn assert_nothing_pressed(
    panel: &Entity<Panel>,
    script: &github::Scripted,
    sent: u64,
    when: &str,
    cx: &mut VisualTestContext,
) {
    panel.read_with(cx, |panel, _| {
        assert!(
            panel.pull.is_none() && !panel.pending,
            "{when}: nothing opens"
        );
        assert_eq!(panel.request_generation, sent, "{when}: no request");
    });
    assert_eq!(script.requests.lock().unwrap().len(), 5, "{when}");
}

/// Return down and up on Send to GitHub and then, once the answer has landed, one Return
/// on the control it gave focus: that Return acts, once, none lost and none doubled. The
/// confirmation goes as the creation is sent, and focus once stayed on its Send, which no
/// frame drew: the Return's key-up then reached nothing that notes it, the toolkit's
/// record of the press stayed (`gpui_kit::base::enter_press_began_on`), and the next
/// Return, taken for its repeat, did nothing.
async fn assert_one_return_presses_what_a_landing_focused(cx: &mut TestAppContext, landed: Landed) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = landing_panel(cx, landed, false).await;
    let sending = app.read_with(cx, |app, _| app.operations.hold());
    key_goes_down(cx, "enter", false);
    key_comes_up(cx, "enter");
    draw(cx);
    let (focus, sent) = land(&app, &panel, &script, landed, sending, cx).await;
    assert!(
        cx.update(|window, cx| gpui_kit::base::enter_press_began_on(&focus, window, cx)),
        "{landed:?}: Send's Return has come up, so no press is recorded on Send"
    );
    landed.answer_press(&script);
    key_goes_down(cx, "enter", false);
    key_comes_up(cx, "enter");
    settle_panel(&app, cx).await;
    draw(cx);
    landed.assert_pressed_once(&panel, &script, sent, cx);
    settle_panel(&app, cx).await;
    draw(cx);
    landed.assert_pressed_once(&panel, &script, sent, cx);
}

#[gpui::test]
async fn one_return_opens_the_row_a_creation_sent_by_return_made(cx: &mut TestAppContext) {
    assert_one_return_presses_what_a_landing_focused(cx, Landed::Row).await;
}

#[gpui::test]
async fn one_return_opens_the_pull_request_a_creation_sent_by_return_was_refused_for(
    cx: &mut TestAppContext,
) {
    assert_one_return_presses_what_a_landing_focused(cx, Landed::Open).await;
}

#[gpui::test]
async fn one_return_refreshes_after_a_creation_sent_by_return_was_refused(cx: &mut TestAppContext) {
    assert_one_return_presses_what_a_landing_focused(cx, Landed::Refresh).await;
}

/// `key`, Return or Space, held on Send to GitHub across the landing that gives `landed`
/// focus presses nothing there: its repeats, as X11 sends them in two batches, a release
/// and a fresh press, alone, or marked held, start no request and open nothing, nor does
/// the key coming up; a fresh press after that acts once. GPUI clicks a focused control
/// as Space or Return comes up where it went down at the same focus, so the release of
/// the repeat after the one that found focus there once opened the new pull request, a
/// read nobody pressed.
async fn assert_a_key_held_across_a_landing_presses_nothing(
    cx: &mut TestAppContext,
    key: &'static str,
    landed: Landed,
) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = landing_panel(cx, landed, true).await;
    let sending = app.read_with(cx, |app, _| app.operations.hold());
    // Return sends as it goes down, Space as the release of its first repeat comes up.
    key_goes_down(cx, key, false);
    draw(cx);
    x11_repeat(cx, key);
    x11_repeat(cx, key);
    let (_, sent) = land(&app, &panel, &script, landed, sending, cx).await;
    for _ in 0..3 {
        x11_repeat(cx, key);
    }
    for held in [false, true, true] {
        key_goes_down(cx, key, held);
        draw(cx);
    }
    x11_repeat(cx, key);
    settle_panel(&app, cx).await;
    draw(cx);
    let name = format!("{key} held on {landed:?}");
    assert_nothing_pressed(&panel, &script, sent, &name, cx);

    key_comes_up(cx, key);
    draw(cx);
    settle_panel(&app, cx).await;
    draw(cx);
    assert_nothing_pressed(&panel, &script, sent, &format!("{name}, come up"), cx);

    landed.answer_press(&script);
    key_goes_down(cx, key, false);
    key_comes_up(cx, key);
    settle_panel(&app, cx).await;
    draw(cx);
    landed.assert_pressed_once(&panel, &script, sent, cx);
}

#[gpui::test]
async fn space_held_on_send_presses_nothing_on_the_row_the_creation_made(cx: &mut TestAppContext) {
    assert_a_key_held_across_a_landing_presses_nothing(cx, "space", Landed::Row).await;
}

#[gpui::test]
async fn space_held_on_send_presses_nothing_on_the_refusals_open_action(cx: &mut TestAppContext) {
    assert_a_key_held_across_a_landing_presses_nothing(cx, "space", Landed::Open).await;
}

#[gpui::test]
async fn space_held_on_send_presses_nothing_on_refresh_after_a_refusal(cx: &mut TestAppContext) {
    assert_a_key_held_across_a_landing_presses_nothing(cx, "space", Landed::Refresh).await;
}

#[gpui::test]
async fn return_held_on_send_presses_nothing_on_the_row_the_creation_made(cx: &mut TestAppContext) {
    assert_a_key_held_across_a_landing_presses_nothing(cx, "enter", Landed::Row).await;
}

#[gpui::test]
async fn return_held_on_send_presses_nothing_on_the_refusals_open_action(cx: &mut TestAppContext) {
    assert_a_key_held_across_a_landing_presses_nothing(cx, "enter", Landed::Open).await;
}

#[gpui::test]
async fn return_held_on_send_presses_nothing_on_refresh_after_a_refusal(cx: &mut TestAppContext) {
    assert_a_key_held_across_a_landing_presses_nothing(cx, "enter", Landed::Refresh).await;
}

/// Space held on Send to GitHub across the creation's landing, as X11 repeats it, with the
/// new row holding focus and refusing the key: the panel as [`land`] leaves it, with the
/// number of its requests so far.
async fn space_held_across_a_creation(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    Entity<Panel>,
    github::Scripted,
    u64,
    &mut VisualTestContext,
) {
    let (fixture, app, panel, script, cx) = landing_panel(cx, Landed::Row, true).await;
    let sending = app.read_with(cx, |app, _| app.operations.hold());
    key_goes_down(cx, "space", false);
    crate::tags::tests::draw(cx);
    x11_repeat(cx, "space");
    let (_, sent) = land(&app, &panel, &script, Landed::Row, sending, cx).await;
    x11_repeat(cx, "space");
    x11_repeat(cx, "space");
    assert_nothing_pressed(&panel, &script, sent, "Space held", cx);
    (fixture, app, panel, script, sent, cx)
}

/// The held key refuses only the keyboard's clicks: a pointer click on the new row while
/// Space is still down opens it, once.
#[gpui::test]
async fn a_click_opens_the_new_row_while_a_held_key_is_refused(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, sent, cx) = space_held_across_a_creation(cx).await;
    let title = whole_in_body(cx, "github-pr-203", "13 pt in 1480 × 973");
    answer_opening_made(&script, true);
    cx.simulate_click(title.center(), Modifiers::none());
    settle_panel(&app, cx).await;
    draw(cx);
    Landed::Row.assert_pressed_once(&panel, &script, sent, cx);
}

/// A key-up lost outside the window costs one press at most: with Space held across the
/// landing and the window left while it was down, the next press of Space or Return there
/// is taken for the held key's, as its next repeat would be, and presses nothing; it ends
/// the hold as it comes up, and the press after it opens the row, once. The window
/// turning inactive ends nothing by itself: under X11 another client's keyboard grab
/// takes the window's focus and gives it back while the key is still down.
async fn assert_a_lost_key_up_costs_one_press(cx: &mut TestAppContext, next: &'static str) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, sent, cx) = space_held_across_a_creation(cx).await;
    cx.deactivate_window();
    cx.update(|window, _| window.activate_window());
    draw(cx);
    // Still held, as after a grab: its repeats press nothing.
    x11_repeat(cx, "space");
    x11_repeat(cx, "space");
    assert_nothing_pressed(&panel, &script, sent, "held through the grab", cx);
    // Left again, and released outside.
    cx.deactivate_window();
    cx.update(|window, _| window.activate_window());
    draw(cx);
    key_goes_down(cx, next, false);
    key_comes_up(cx, next);
    settle_panel(&app, cx).await;
    draw(cx);
    assert_nothing_pressed(&panel, &script, sent, "the press after the lost key-up", cx);

    answer_opening_made(&script, true);
    key_goes_down(cx, next, false);
    key_comes_up(cx, next);
    settle_panel(&app, cx).await;
    draw(cx);
    Landed::Row.assert_pressed_once(&panel, &script, sent, cx);
}

#[gpui::test]
async fn a_key_up_lost_outside_the_window_costs_one_space_at_most(cx: &mut TestAppContext) {
    assert_a_lost_key_up_costs_one_press(cx, "space").await;
}

#[gpui::test]
async fn a_key_up_lost_outside_the_window_costs_one_return_at_most(cx: &mut TestAppContext) {
    assert_a_lost_key_up_costs_one_press(cx, "enter").await;
}

/// A key held through a keyboard grab outlasts another key's press: with Space held across
/// the landing, the window left and back while it is down and Space repeating again, a
/// Return pressed and released on the row presses nothing, nor do Space's repeats after
/// it; once Space has come up, a fresh press opens the row, once.
#[gpui::test]
async fn a_key_held_through_a_grab_outlasts_another_keys_press(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, sent, cx) = space_held_across_a_creation(cx).await;
    cx.deactivate_window();
    cx.update(|window, _| window.activate_window());
    draw(cx);
    x11_repeat(cx, "space");
    key_goes_down(cx, "enter", false);
    key_comes_up(cx, "enter");
    draw(cx);
    x11_repeat(cx, "space");
    x11_repeat(cx, "space");
    settle_panel(&app, cx).await;
    draw(cx);
    assert_nothing_pressed(&panel, &script, sent, "Space still down", cx);

    key_comes_up(cx, "space");
    draw(cx);
    answer_opening_made(&script, true);
    key_goes_down(cx, "space", false);
    key_comes_up(cx, "space");
    settle_panel(&app, cx).await;
    draw(cx);
    Landed::Row.assert_pressed_once(&panel, &script, sent, cx);
}

/// Return pressed twice on the new row, the first press coming after a key-up the panel
/// never heard: the first presses nothing and ends the hold as it comes up, and the second
/// opens the row, once.
async fn assert_the_second_return_opens_the_row(
    app: &Entity<GitTurtle>,
    panel: &Entity<Panel>,
    script: &github::Scripted,
    sent: u64,
    cx: &mut VisualTestContext,
) {
    use crate::tags::tests::draw;
    key_goes_down(cx, "enter", false);
    key_comes_up(cx, "enter");
    settle_panel(app, cx).await;
    draw(cx);
    assert_nothing_pressed(panel, script, sent, "the press after the lost key-up", cx);
    answer_opening_made(script, true);
    key_goes_down(cx, "enter", false);
    key_comes_up(cx, "enter");
    settle_panel(app, cx).await;
    draw(cx);
    Landed::Row.assert_pressed_once(panel, script, sent, cx);
}

/// A key-up lost after focus left the row costs one press at most: with Space held across
/// the landing, focus moved off the row and back and Space released unheard meanwhile,
/// the next Return on the row presses nothing, and the one after it opens the row.
#[gpui::test]
async fn a_key_up_lost_after_focus_left_the_row_costs_one_press_at_most(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, sent, cx) = space_held_across_a_creation(cx).await;
    let row = Landed::Row.focus(&panel, cx);
    let elsewhere = Landed::Refresh.focus(&panel, cx);
    cx.update(|window, cx| elsewhere.focus(window, cx));
    draw(cx);
    cx.update(|window, cx| row.focus(window, cx));
    draw(cx);
    assert_the_second_return_opens_the_row(&app, &panel, &script, sent, cx).await;
}

/// A key that came up unheard before the creation was sent costs one press at most. Space
/// goes down on Send to GitHub and comes up where the panel does not hear it: with focus
/// on nothing the panel draws, where a key going down marks the press, or, with `away`,
/// outside the window. The creation, sent by a click, lands with that press still
/// recorded: the next Return on the row presses nothing, and the one after it opens the
/// row.
async fn assert_a_key_up_lost_before_the_send_costs_one_press(cx: &mut TestAppContext, away: bool) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = landing_panel(cx, Landed::Row, true).await;
    key_goes_down(cx, "space", false);
    if away {
        cx.deactivate_window();
        cx.update(|window, _| window.activate_window());
    } else {
        let send = cx.update(|window, cx| window.focused(cx)).expect("Send");
        cx.update(|window, cx| window.blur(cx));
        draw(cx);
        key_comes_up(cx, "space");
        key_goes_down(cx, "space", false);
        key_comes_up(cx, "space");
        cx.update(|window, cx| send.focus(window, cx));
    }
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.confirm.is_some() && !panel.pending),
        "nothing was sent"
    );
    let send = whole_in_body(cx, "github-confirm-send", "Send to GitHub");
    cx.simulate_click(send.center(), Modifiers::none());
    settle_panel(&app, cx).await;
    draw(cx);
    assert_eq!(script.asked("POST", "/pulls"), 1, "one creation was sent");
    let row = Landed::Row.focus(&panel, cx);
    assert!(cx.update(|window, _| row.is_focused(window)));
    let sent = panel.read_with(cx, |panel, _| panel.request_generation);
    assert_the_second_return_opens_the_row(&app, &panel, &script, sent, cx).await;
}

#[gpui::test]
async fn a_key_up_lost_outside_the_panels_reach_costs_one_press_at_most(cx: &mut TestAppContext) {
    assert_a_key_up_lost_before_the_send_costs_one_press(cx, false).await;
}

#[gpui::test]
async fn a_key_up_lost_outside_the_window_before_the_send_costs_one_press_at_most(
    cx: &mut TestAppContext,
) {
    assert_a_key_up_lost_before_the_send_costs_one_press(cx, true).await;
}

/// A closed panel, kept warm for its repository, hears none of the window's keys, and an
/// open one hears them, reopened too.
#[gpui::test]
async fn only_an_open_panel_hears_the_windows_keys(cx: &mut TestAppContext) {
    let (_fixture, app, panel, _script, cx) = creation_panel(cx, Vec::new(), "feature");
    let hears =
        |cx: &mut VisualTestContext| panel.read_with(cx, |panel, _| panel.hears_keys.is_some());
    assert!(!hears(cx), "closed");
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
    settle_panel(&app, cx).await;
    assert!(hears(cx), "reopened");
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    assert!(!hears(cx), "closed again");
}

/// A creation refused for an existing pull request leaves focus on the remedy its line
/// names, drawn with its ring whole at `at`: Open #7 where the loaded list holds the pull
/// request, and Refresh PRs where it does not, the line whole in the body's view with it.
/// Tab goes on from there inside the panel and Shift+Tab comes back, and Escape closes
/// the panel. Focus once stayed on Send, which went with its confirmation: nothing showed
/// focus, Tab started again from the window's first stop and Escape did nothing.
async fn assert_a_refusal_gives_its_remedy_focus(
    cx: &mut TestAppContext,
    landed: Landed,
    at: (u8, f32, f32),
) {
    use crate::tags::tests::draw;
    let name = format!("{landed:?} at {} pt in {} × {}", at.0, at.1, at.2);
    let (_fixture, app, panel, script, cx) = creation_panel(cx, landed.rows(), "feature");
    crate::focus_ring::sweep::prepare(&app, cx);
    send_creation(&app, &panel, &script, at, (422, github::EXISTS), cx).await;
    let focus = landed.focus(&panel, cx);
    assert!(
        cx.update(|window, _| focus.is_focused(window)),
        "{name}: the remedy holds focus"
    );
    whole_in_body(cx, "github-error", &name);
    let control = whole_in_body(cx, landed.selector(), &name);
    assert_ringed_whole(cx, control, &name);
    assert_eq!(script.requests.lock().unwrap().len(), 5, "{name}");

    cx.simulate_keystrokes("tab");
    draw(cx);
    let (next, inside) = cx.update(|window, cx| {
        let inside = window
            .context_stack()
            .iter()
            .any(|context| context.contains(review::BODY));
        (window.focused(cx), inside)
    });
    assert!(
        inside && next.is_some() && next.as_ref() != Some(&focus),
        "{name}: Tab moves on inside the panel"
    );
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    assert!(
        cx.update(|window, _| focus.is_focused(window)),
        "{name}: Shift+Tab comes back"
    );
    let control = whole_in_body(cx, landed.selector(), &name);
    assert_ringed_whole(cx, control, &name);

    escape(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "{name}: Escape closes the panel"
    );
    assert_eq!(script.requests.lock().unwrap().len(), 5, "{name}");
}

#[gpui::test]
async fn a_refusal_gives_open_existing_focus_at_13_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_a_refusal_gives_its_remedy_focus(cx, Landed::Open, (13, 461., 490.)).await;
}

#[gpui::test]
async fn a_refusal_gives_open_existing_focus_at_18_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_a_refusal_gives_its_remedy_focus(cx, Landed::Open, (18, 461., 490.)).await;
}

#[gpui::test]
async fn a_refusal_with_no_row_gives_refresh_focus_at_13_pt_in_a_half_tile(
    cx: &mut TestAppContext,
) {
    assert_a_refusal_gives_its_remedy_focus(cx, Landed::Refresh, (13, 461., 490.)).await;
}

#[gpui::test]
async fn a_refusal_with_no_row_gives_refresh_focus_at_18_pt_in_a_half_tile(
    cx: &mut TestAppContext,
) {
    assert_a_refusal_gives_its_remedy_focus(cx, Landed::Refresh, (18, 461., 490.)).await;
}

/// Open #7's accessible name says what it opens, "Open pull request #7", where its label,
/// beside the line that names the pull request, stays "Open #7": read alone, as a screen
/// reader lists a window's buttons, the label named nothing.
#[gpui::test]
async fn open_existing_is_named_by_what_it_opens(cx: &mut TestAppContext) {
    let name = "13 pt in 1480 × 973";
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows_holding_seven(), "feature");
    NAMED_FOR_READING.with(|named| named.borrow_mut().clear());
    let at = (13, 1480., 973.);
    click_creation(&app, &panel, &script, at, (422, github::EXISTS), cx).await;
    let action = whole_in_body(cx, "github-open-existing", name);
    assert_eq!(
        NAMED_FOR_READING.with(|named| named.borrow().get("github-open-existing").cloned()),
        Some("Open pull request #7".into())
    );
    // Its label is the short one: the Button is narrower than its name alone would be.
    let named = cx.update(|window, _| {
        crate::views::shaped_width(
            "Open pull request #7",
            appearance::ui_text(13.),
            FontWeight::NORMAL,
            window,
        )
    });
    assert!(
        action.size.width < named,
        "the label stays Open #7: {action:?} against {named:?}"
    );
}

/// The line under rows a creation's answer gave is the list's empty line in kind: the 12 px
/// muted secondary text, at the rows' text inset, and
/// read by an assistive technology as static text named by the whole line, as the empty
/// line it stands in for is.
async fn assert_the_partial_list_line_is_the_empty_lines_kind(
    cx: &mut TestAppContext,
    at: (u8, f32, f32),
) {
    use crate::native_accessibility::written;
    const LINE: &str = "Only the new pull request is shown · Refresh PRs loads the open ones";
    let name = format!("{} pt in {} × {}", at.0, at.1, at.2);
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    crate::focus_ring::sweep::prepare(&app, cx);
    let answer = made(false).to_string();
    send_creation(&app, &panel, &script, at, (201, &answer), cx).await;
    let line = whole_in_body(cx, "github-list-partial", &name);
    let size = appearance::ui_text(12.);
    let muted = cx.read(|cx| gpui::Hsla::from(rgb(palette(cx).muted)));
    assert_eq!(
        appearance::drawn_size("github-list-partial"),
        Some(size),
        "{name}: the 12 px secondary size"
    );
    assert_eq!(
        appearance::drawn_color("github-list-partial"),
        Some(muted),
        "{name}: muted"
    );
    let title = cx
        .debug_bounds("github-pr-title-203")
        .expect("the row's title");
    assert!(
        (line.left() + text_inset() - title.left()).abs() < px(0.5),
        "{name}: the line's text {line:?} starts where the row's {title:?} does"
    );
    let read = |id: &str| {
        written::get(id).map(|written| written.node).map(|node| {
            (
                node.role(),
                node.label().or(node.value()).map(str::to_owned),
            )
        })
    };
    let partial = read("github-list-partial").expect("the line is written");
    assert_eq!(partial.1.as_deref(), Some(LINE), "{name}: named whole");

    // The empty line the same list draws once its rows go.
    type_into_destination(&panel, "x", cx);
    assert!(cx.debug_bounds("github-list-empty").is_some(), "{name}");
    let empty = read("github-list-empty-line").expect("the empty line is written");
    assert_eq!(partial.0, empty.0, "{name}: read as the empty line is");
    assert_eq!(
        appearance::drawn_size("github-list-empty-line"),
        Some(size),
        "{name}: the empty line's size"
    );
    assert_eq!(
        appearance::drawn_color("github-list-empty-line"),
        Some(muted)
    );
}

#[gpui::test]
async fn the_partial_list_line_is_drawn_and_read_as_the_empty_line_is(cx: &mut TestAppContext) {
    assert_the_partial_list_line_is_the_empty_lines_kind(cx, (13, 461., 490.)).await;
}

#[gpui::test]
async fn the_partial_list_line_is_drawn_and_read_as_the_empty_line_is_at_18_pt(
    cx: &mut TestAppContext,
) {
    assert_the_partial_list_line_is_the_empty_lines_kind(cx, (18, 461., 490.)).await;
}

/// Types `text` into the open panel's destination field, as a person does, and draws.
fn type_into_destination(panel: &Entity<Panel>, text: &str, cx: &mut VisualTestContext) {
    use crate::tags::tests::draw;
    cx.update(|window, cx| {
        let field = panel.read(cx).destination.read(cx).focus_handle(cx);
        field.focus(window, cx)
    });
    draw(cx);
    cx.simulate_input(text);
    draw(cx);
}

/// The destination field's text.
fn destination_text(panel: &Entity<Panel>, cx: &mut VisualTestContext) -> String {
    panel.read_with(cx, |panel, cx| {
        panel.destination.read(cx).value().to_string()
    })
}

/// The refusal's action never outlives its repository: once the destination names another
/// one, the line that named pull request #7 and its Open #7 are gone, and nothing reads
/// that repository's #7. The edit once left both drawn, and the press read the pull
/// request of that number in whatever repository the field then named.
#[gpui::test]
async fn open_existing_goes_as_the_destination_names_another_repository(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let name = "13 pt in 1480 × 973";
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows_holding_seven(), "feature");
    let at = (13, 1480., 973.);
    click_creation(&app, &panel, &script, at, (422, github::EXISTS), cx).await;
    let action = whole_in_body(cx, "github-open-existing", name);
    assert_eq!(script.requests.lock().unwrap().len(), 5);

    type_into_destination(&panel, "x", cx);
    assert_ne!(destination_text(&panel, cx), "fixture/repo", "another one");
    assert!(
        cx.debug_bounds("github-open-existing").is_none(),
        "the action goes with its repository"
    );
    assert!(
        cx.debug_bounds("github-error").is_none(),
        "and the line that named its pull request"
    );
    panel.read_with(cx, |panel, _| {
        assert!(panel.existing.is_none() && panel.error.is_none());
        assert!(panel.listed.is_none() && panel.rows.is_empty());
    });
    // A press where the action stood reads nothing.
    cx.simulate_click(action.center(), Modifiers::none());
    settle_panel(&app, cx).await;
    draw(cx);
    assert_eq!(
        script.requests.lock().unwrap().len(),
        5,
        "no pull request of the other repository is read"
    );
    assert!(panel.read_with(cx, |panel, _| panel.pull.is_none()));
}

/// Whatever puts another repository's name in the destination field without the field's
/// edit, Open #7 is drawn only while the field names the repository the creation was
/// refused in, and its press, checked again as it is pressed, reads nothing otherwise:
/// back on that repository, it opens its #7 once.
#[gpui::test]
async fn open_existing_is_offered_only_in_the_repository_it_was_refused_in(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let name = "13 pt in 1480 × 973";
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows_holding_seven(), "feature");
    let at = (13, 1480., 973.);
    click_creation(&app, &panel, &script, at, (422, github::EXISTS), cx).await;
    whole_in_body(cx, "github-open-existing", name);
    let name_repository = |named: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel
                    .destination
                    .update(cx, |input, cx| input.set_value(named, window, cx));
                cx.notify();
            })
        });
        draw(cx);
    };
    name_repository("fixture/other", cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.existing.is_some()),
        "no edit of the field took the pull request"
    );
    whole_in_body(cx, "github-error", name);
    assert!(
        cx.debug_bounds("github-open-existing").is_none(),
        "no action in another repository"
    );
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.open_existing(window, cx)));
    settle_panel(&app, cx).await;
    draw(cx);
    assert_eq!(
        script.requests.lock().unwrap().len(),
        5,
        "its press reads nothing there"
    );
    assert!(panel.read_with(cx, |panel, _| panel.pull.is_none() && !panel.pending));

    name_repository("fixture/repo", cx);
    let action = whole_in_body(cx, "github-open-existing", name);
    answer_opening(&script);
    cx.simulate_click(action.center(), Modifiers::none());
    settle_panel(&app, cx).await;
    draw(cx);
    assert_eq!(
        panel.read_with(cx, |panel, _| panel.pull.as_ref().map(|pull| pull.number)),
        Some(7)
    );
    assert_eq!(openings(&script), 1, "opened once");
    assert!(script.asked("GET", "repos/fixture/repo/pulls/7") >= 1);
    assert!(
        script
            .requests
            .lock()
            .unwrap()
            .iter()
            .all(|request| !request.endpoint.contains("fixture/other")),
        "nothing of the other repository was read"
    );
}

/// A creation after the destination was edited away and back shows its row alone and says
/// so: the edit took the listed rows, so the list no longer holds that repository's page.
/// It once kept the repository as listed and showed the new row as the whole list.
#[gpui::test]
async fn a_creation_after_the_destination_was_edited_away_and_back_shows_only_its_row(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let name = "13 pt in 1480 × 973";
    let rows = vec![listed_pull(7, "fixture:other", "main")];
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows, "feature");
    cx.simulate_resize(size(px(1480.), px(973.)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
    settle_panel(&app, cx).await;
    draw(cx);
    type_into_destination(&panel, "x", cx);
    assert_ne!(destination_text(&panel, cx), "fixture/repo", "edited away");
    cx.simulate_keystrokes("backspace");
    draw(cx);
    assert_eq!(destination_text(&panel, cx), "fixture/repo", "and back");
    assert!(numbers(&panel, cx).is_empty(), "the edit took the rows");
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;

    let at = (13, 1480., 973.);
    let answer = made(false).to_string();
    send_creation(&app, &panel, &script, at, (201, &answer), cx).await;
    assert_eq!(numbers(&panel, cx), [203]);
    assert!(
        panel.read_with(cx, |panel, _| panel.created_only),
        "the list holds no page of the repository"
    );
    let row = whole_in_body(cx, "github-pr-card-203", name);
    let line = whole_in_body(cx, "github-list-partial", name);
    assert!(line.top() >= row.bottom(), "the line stands under the row");
}

/// The destination's edit takes what the list held with its rows: a row a creation's
/// answer gave, alone and said to be, leaves the list empty and reading as one never
/// loaded.
#[gpui::test]
async fn editing_the_destination_forgets_what_the_list_held(cx: &mut TestAppContext) {
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    let at = (13, 1480., 973.);
    let answer = made(false).to_string();
    send_creation(&app, &panel, &script, at, (201, &answer), cx).await;
    assert!(panel.read_with(cx, |panel, _| panel.created_only && panel.listed.is_some()));
    type_into_destination(&panel, "x", cx);
    panel.read_with(cx, |panel, _| {
        assert!(panel.rows.is_empty() && panel.listed.is_none() && !panel.created_only);
    });
    whole_in_body(cx, "github-list-empty", "13 pt in 1480 × 973");
    assert!(cx.debug_bounds("github-list-partial").is_none());
}

/// A request that starts takes the refused creation's pull request with its line: Refresh
/// PRs after the refusal, though it fails, leaves no pull request to open.
#[gpui::test]
async fn a_request_that_starts_forgets_the_refused_creations_pull_request(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let name = "13 pt in 1480 × 973";
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows_holding_seven(), "feature");
    let at = (13, 1480., 973.);
    click_creation(&app, &panel, &script, at, (422, github::EXISTS), cx).await;
    whole_in_body(cx, "github-open-existing", name);
    assert!(panel.read_with(cx, |panel, _| panel.existing.is_some()));

    let refresh = whole_in_body(cx, "github-refresh", name);
    script.answer(500, "{}");
    let read = app.read_with(cx, |app, _| app.operations.hold());
    cx.simulate_click(refresh.center(), Modifiers::none());
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert!(panel.pending, "Refresh PRs reads");
        assert!(panel.existing.is_none(), "as the request starts");
    });
    drop(read);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert!(panel.error.is_some() && panel.error.as_deref() != Some(HELD));
        assert!(panel.existing.is_none());
    });
    assert!(cx.debug_bounds("github-open-existing").is_none());
}

/// A refusal's line that lands above the body, where every line stands while a
/// conversation is open, is in view there, so the frame that draws it takes the request to
/// show it. Kept, the request moved the body to the line once it flowed among the content
/// again, as the conversation closed, away from what the person was reading.
#[gpui::test]
async fn a_refusal_drawn_above_the_body_asks_for_no_reveal_later(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows_holding_seven(), "feature");
    let at = (13, 461., 490.);
    let answer = (422, github::EXISTS);
    let send = review_creation(&app, &panel, &script, at, answer, false, cx).await;
    let identity = github::review::fixture_pull(false)
        .capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let target = Client(UiTransport::Fixture { moved: false })
        .review_threads(&identity, None, &OperationControl::default())
        .unwrap()
        .items[0]
        .target
        .clone();
    let converse = |open: Option<CapturedThread>, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.conversations.active = open;
                cx.notify();
            })
        });
        draw(cx);
    };
    converse(Some(target), cx);
    cx.update(|window, cx| send.focus(window, cx));
    draw(cx);
    press_return(cx);
    settle_panel(&app, cx).await;
    draw(cx);
    draw(cx);
    assert_eq!(
        panel
            .read_with(cx, |panel, _| panel.error.clone())
            .as_deref(),
        Some(HELD)
    );
    let body = cx.debug_bounds("github-panel").expect("the body");
    let line = cx.debug_bounds("github-error").expect("the line");
    assert!(
        line.bottom() <= body.top(),
        "the line {line:?} stands above the body {body:?}"
    );
    assert!(
        !panel.read_with(cx, |panel, _| panel.show_line.get()),
        "in view there, it asks for no reveal"
    );

    // Focus on Review submission… at the form's foot as the conversation closes: the line
    // flows among the content, above the body's view, and the body stays.
    let foot = panel
        .read_with(cx, |panel, _| {
            panel.review.buttons.kept("github-review-submit")
        })
        .expect("Review submission…");
    cx.update(|window, cx| foot.focus(window, cx));
    draw(cx);
    whole_in_body(cx, "github-review-submit", "at the form's foot");
    let body = cx.debug_bounds("github-panel").expect("the body");
    let form = cx.debug_bounds("github-create-fields").expect("the form");
    assert!(
        form.top() < body.top(),
        "the form's top {form:?} lies above the body's view {body:?}"
    );
    converse(None, cx);
    draw(cx);
    let body = cx.debug_bounds("github-panel").expect("the body");
    let line = cx.debug_bounds("github-error").expect("the line");
    assert!(
        line.bottom() <= body.top(),
        "the body {body:?} did not move to the line {line:?}"
    );
    whole_in_body(cx, "github-review-submit", "where focus is");
}

/// Return held on Send to GitHub types nothing into the draft it was sent from: a review,
/// a comment or a reply whose send fails keeps its text byte for byte through the held
/// key's repeats, while it is sent and once the failure has given the composer back, and
/// through an unpaired release, another key and the next repeat; after the key-up a fresh
/// press types its line. Sending moves focus off Send to the composer the draft was
/// written in, which is disabled only while the request runs: each repeat after the
/// failure typed a new line into the kept draft (decided 2026-11-11: a Return that opens
/// or focuses a composer never types into it).
async fn assert_a_return_held_on_send_types_nothing_into_its_draft(
    cx: &mut TestAppContext,
    composed: Composed,
) {
    use crate::branch_actions::tests::enter;
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = repository_window(cx);
    let script = github::Scripted::default();
    let scripted = script.clone();
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let pull = github::review::fixture_pull(false);
    let repository = Repository::parse("gitturtle-fixture/native-review").unwrap();
    let mut threads = Client(UiTransport::Fixture { moved: false })
        .review_threads(
            &pull.capture(repository),
            None,
            &OperationControl::default(),
        )
        .unwrap();
    for thread in &mut threads.items {
        thread.target.account = github::Scripted::LOGIN.into();
    }
    // The pull request read again before the write, then the write refused; a reply's
    // first read finds the script empty, as a lost connection answers nothing.
    if composed != Composed::Reply {
        script.answer(200, serde_json::to_string(&pull).unwrap());
        script.answer(422, r#"{"message":"Validation Failed"}"#);
    }
    let panel = cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        let panel = cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx));
        panel.update(cx, |panel, cx| {
            panel.scripted = Some(scripted);
            panel.account = Some(github::Scripted::LOGIN.into());
            panel.notice = None;
            panel.destination.update(cx, |input, cx| {
                input.set_value("gitturtle-fixture/native-review", window, cx)
            });
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Review;
            panel.discussion = composed == Composed::Comment;
            if composed == Composed::Reply {
                panel.receive_threads(threads, None);
            }
            panel.close(window, cx);
        });
        panel
    });
    cx.simulate_resize(size(px(1480.), px(973.)));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    draw(cx);
    cx.update(|window, cx| {
        window.activate_window();
        app.update(cx, |app, cx| app.open_github(window, cx))
    });
    settle_panel(&app, cx).await;
    draw(cx);
    // The draft written, then its submission reviewed: an edit takes a confirmation away.
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            if composed == Composed::Reply {
                let target = panel.conversations.threads[0].target.clone();
                panel.begin_reply(target, window, cx);
                panel
                    .conversations
                    .input
                    .update(cx, |input, cx| input.set_value(TYPED, window, cx));
            } else {
                panel
                    .body
                    .update(cx, |input, cx| input.set_value(TYPED, window, cx));
            }
        })
    });
    draw(cx);
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            if composed == Composed::Reply {
                panel.review_reply(window, cx);
            } else {
                panel.review_submission(window, cx);
            }
        })
    });
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.confirm.is_some()),
        "{composed:?}: the submission is reviewed: {:?}",
        panel.read_with(cx, |panel, _| panel.error.clone())
    );
    let send = panel
        .read_with(cx, |panel, _| {
            panel.review.buttons.kept("github-confirm-send")
        })
        .expect("Send to GitHub");
    cx.update(|window, cx| send.focus(window, cx));
    draw(cx);

    let sending = app.read_with(cx, |app, _| app.operations.hold());
    enter(cx, Some(false));
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.pending && panel.confirm.is_none()),
        "{composed:?}: Return on Send to GitHub sends"
    );
    assert!(
        composed.focused(&panel, cx),
        "{composed:?}: focus goes to the composer the draft was written in"
    );
    let unchanged = |cx: &mut VisualTestContext, when: &str| {
        assert_eq!(composed.text(&panel, cx), TYPED, "{composed:?}, {when}");
    };
    hold_return(cx, "while it is sent", unchanged);

    drop(sending);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert!(
            !panel.pending && panel.confirm.is_none() && panel.error.is_some(),
            "{composed:?}: the send fails and says so: {:?}",
            panel.error
        );
    });
    assert_eq!(composed.failed(&script), 1, "{composed:?}: sent once");
    // A reply's failure is drawn in its composer, which keeps focus; a review's and a
    // comment's answer on the panel's top line, where focus goes to the failure's line.
    draw(cx);
    if composed == Composed::Reply {
        assert!(
            composed.focused(&panel, cx),
            "{composed:?}: the kept draft's composer holds focus"
        );
    } else {
        assert!(
            on_failure_line(cx),
            "{composed:?}: the failure's line holds focus"
        );
    }
    hold_return(cx, "once it has failed", unchanged);
    // An unpaired release with its press, then another key and the next repeat, which the
    // toolkit counts a fresh press.
    enter(cx, None);
    enter(cx, Some(false));
    draw(cx);
    key_goes_down(cx, "left", false);
    key_comes_up(cx, "left");
    draw(cx);
    enter(cx, Some(false));
    draw(cx);
    unchanged(cx, "the repeat after an unpaired release and another key");

    enter(cx, None);
    draw(cx);
    enter(cx, Some(false));
    draw(cx);
    let typed = composed.text(&panel, cx);
    if composed == Composed::Reply {
        assert!(
            typed.len() == TYPED.len() + 1 && typed.replace('\n', "") == TYPED.replace('\n', ""),
            "{composed:?}: a fresh press after the key-up types its line: {typed:?}"
        );
    } else {
        unchanged(cx, "a fresh press on the failure's line, which takes none");
    }
    enter(cx, None);
    draw(cx);
    assert_eq!(
        composed.failed(&script),
        1,
        "{composed:?}: nothing was sent again"
    );
    assert!(
        panel.read_with(cx, |panel, _| !panel.pending && panel.confirm.is_none()),
        "{composed:?}: nothing was reviewed again"
    );
}

#[gpui::test]
async fn a_return_held_on_send_types_nothing_into_a_review_that_fails(cx: &mut TestAppContext) {
    assert_a_return_held_on_send_types_nothing_into_its_draft(cx, Composed::Review).await;
}

#[gpui::test]
async fn a_return_held_on_send_types_nothing_into_a_comment_that_fails(cx: &mut TestAppContext) {
    assert_a_return_held_on_send_types_nothing_into_its_draft(cx, Composed::Comment).await;
}

#[gpui::test]
async fn a_return_held_on_send_types_nothing_into_a_reply_that_fails(cx: &mut TestAppContext) {
    assert_a_return_held_on_send_types_nothing_into_its_draft(cx, Composed::Reply).await;
}

/// Return held on Send to GitHub for a creation that fails changes nothing of its form:
/// sending gives focus to the title, a single-line field that takes no Return, so the held
/// key's repeats, while the creation is sent and once it has failed, type nothing into the
/// title, the branches or the description, review nothing again and send nothing again,
/// nor does a fresh press after the key-up.
#[gpui::test]
async fn a_return_held_on_send_changes_nothing_of_a_creation_that_fails(cx: &mut TestAppContext) {
    use crate::branch_actions::tests::enter;
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    let refused = (422, r#"{"message":"Validation Failed"}"#);
    let at = (13, 1480., 973.);
    let send = review_creation(&app, &panel, &script, at, refused, true, cx).await;
    cx.update(|window, cx| {
        window.activate_window();
        send.focus(window, cx)
    });
    draw(cx);
    let form = |cx: &mut VisualTestContext| {
        panel.read_with(cx, |panel, cx| {
            let fields = [&panel.title, &panel.head, &panel.base]
                .map(|input| input.read(cx).value().to_string());
            (fields, panel.body.read(cx).value().to_string())
        })
    };
    let typed = form(cx);
    let in_title = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let title = panel.read(cx).title.read(cx).focus_handle(cx);
            title.is_focused(window)
        })
    };
    let sending = app.read_with(cx, |app, _| app.operations.hold());
    enter(cx, Some(false));
    draw(cx);
    assert!(panel.read_with(cx, |panel, _| panel.pending), "sent");
    assert!(in_title(cx), "focus goes to the title");
    let unchanged = |cx: &mut VisualTestContext, when: &str| {
        assert_eq!(form(cx), typed, "{when}");
        assert!(
            panel.read_with(cx, |panel, _| panel.confirm.is_none()),
            "{when}: nothing is reviewed again"
        );
        assert!(script.asked("POST", "/pulls") <= 1, "{when}: sent once");
    };
    hold_return(cx, "while it is sent", unchanged);
    assert_eq!(
        script.requests.lock().unwrap().len(),
        2,
        "the held creation has asked nothing yet"
    );
    drop(sending);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert!(
            panel.create && !panel.pending && panel.existing.is_none(),
            "the form stays open"
        );
        assert!(
            panel
                .error
                .as_deref()
                .is_some_and(|error| error.contains("No automatic retry was made")),
            "the refusal every other write gets: {:?}",
            panel.error
        );
    });
    assert_eq!(script.requests.lock().unwrap().len(), 5);
    assert_eq!(script.asked("POST", "/pulls"), 1, "one creation was sent");
    draw(cx);
    assert!(
        !in_title(cx) && on_failure_line(cx),
        "focus goes to the failure's line"
    );
    hold_return(cx, "once it has failed", unchanged);
    enter(cx, None);
    draw(cx);
    enter(cx, Some(false));
    enter(cx, None);
    settle_panel(&app, cx).await;
    draw(cx);
    unchanged(cx, "a fresh press on the failure's line");
    assert_eq!(script.requests.lock().unwrap().len(), 5, "nothing follows");
    assert!(panel.read_with(cx, |panel, _| !panel.pending));
}

/// A key held on Send to GitHub types nothing into the field Send hands focus to. Under
/// X11 a held key repeats as a release and a fresh press, and a pair the client reads in
/// two batches reaches the window as a key-up while the key is still down: Space, which
/// clicks as it comes up, then sends mid-hold, as Return does going down, focus goes to
/// the title, the review body or the reply, and every later repeat is a key-down there.
/// The field takes none while the request runs; once the send had ended, each of Space's
/// repeats typed a space into the kept draft, over a selection left in it. `key`'s
/// repeats, alone as one batch gives them and split, change nothing of the field while
/// `handed` is sent or once it has ended, nor does the key coming up; a fresh press after
/// that types its character once.
async fn assert_a_key_held_on_send_types_nothing(
    cx: &mut TestAppContext,
    key: &'static str,
    handed: Handed,
) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, cx) = handing_panel(cx, handed).await;
    let field = handed.focus(&panel, cx);
    let typed = handed.text(&panel, cx);
    let name = format!("{key} held on Send for {handed:?}");
    let sending = app.read_with(cx, |app, _| app.operations.hold());
    x11_key_down(cx, key);
    draw(cx);
    if key == "space" {
        assert!(
            panel.read_with(cx, |panel, _| !panel.pending && panel.confirm.is_some()),
            "{name}: Space sends only as it comes up"
        );
        x11_split_repeat(cx, key);
    }
    assert!(
        panel.read_with(cx, |panel, _| panel.pending && panel.confirm.is_none()),
        "{name}: it sends"
    );
    assert!(
        cx.update(|window, _| field.is_focused(window)),
        "{name}: focus goes to the field the draft was written in"
    );
    let hold = |cx: &mut VisualTestContext, when: &str| {
        for split in [false, false, true, false, true, true] {
            if split {
                x11_split_repeat(cx, key);
            } else {
                x11_key_down(cx, key);
                draw(cx);
            }
            assert_eq!(handed.text(&panel, cx), typed, "{name}, {when}");
        }
    };
    hold(cx, "while it is sent");
    drop(sending);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert!(!panel.pending && panel.confirm.is_none(), "{name}: it ends");
        assert_eq!(
            panel.error.is_none(),
            handed.sent(),
            "{name}: {:?}",
            panel.error
        );
    });
    // A failure that answers on the panel's top line takes focus to its line, which is no
    // text field; a reply's stays in its composer, and an accepted send leaves focus where
    // Send handed it.
    let on_line = handed.rests_on_line();
    assert_eq!(
        (on_failure_stop(&panel, cx), field_holds(&field, cx)),
        (on_line, !on_line),
        "{name}: focus rests on the failure's line, or stays in the field"
    );
    hold(cx, "once the send has ended");
    if on_line {
        // The key is still down as focus comes back to the field, as a click in it brings
        // it: the press that sent stays latched across the line, and types nothing there.
        cx.update(|window, cx| field.focus(window, cx));
        draw(cx);
        hold(cx, "back in the field with the key still down");
    }
    key_comes_up(cx, key);
    draw(cx);
    assert_eq!(handed.text(&panel, cx), typed, "{name}, come up");

    // A fresh press in that field types once: a title takes no Return.
    cx.update(|window, cx| field.focus(window, cx));
    draw(cx);
    x11_key_down(cx, key);
    key_comes_up(cx, key);
    draw(cx);
    let fresh = handed.text(&panel, cx);
    if (key, handed) == ("enter", Handed::Creation) {
        assert_eq!(fresh, typed, "{name}: a title takes no Return");
    } else {
        let character = if key == "space" { ' ' } else { '\n' };
        let count = |text: &str| text.chars().filter(|held| *held == character).count();
        assert!(
            fresh.len() == typed.len() + 1 && count(&fresh) == count(&typed) + 1,
            "{name}: a fresh press types once: {fresh:?}"
        );
    }
    assert!(
        panel.read_with(cx, |panel, _| !panel.pending && panel.confirm.is_none()),
        "{name}: nothing is reviewed or sent again"
    );
}

#[gpui::test]
async fn space_held_on_send_types_nothing_into_the_title_of_a_creation_that_fails(
    cx: &mut TestAppContext,
) {
    assert_a_key_held_on_send_types_nothing(cx, "space", Handed::Creation).await;
}

#[gpui::test]
async fn space_held_on_send_types_nothing_into_a_review_that_fails(cx: &mut TestAppContext) {
    let handed = Handed::Wrote(Composed::Review, false);
    assert_a_key_held_on_send_types_nothing(cx, "space", handed).await;
}

#[gpui::test]
async fn space_held_on_send_types_nothing_into_a_review_that_is_sent(cx: &mut TestAppContext) {
    let handed = Handed::Wrote(Composed::Review, true);
    assert_a_key_held_on_send_types_nothing(cx, "space", handed).await;
}

#[gpui::test]
async fn space_held_on_send_types_nothing_into_a_comment_that_fails(cx: &mut TestAppContext) {
    let handed = Handed::Wrote(Composed::Comment, false);
    assert_a_key_held_on_send_types_nothing(cx, "space", handed).await;
}

#[gpui::test]
async fn space_held_on_send_types_nothing_into_a_comment_that_is_sent(cx: &mut TestAppContext) {
    let handed = Handed::Wrote(Composed::Comment, true);
    assert_a_key_held_on_send_types_nothing(cx, "space", handed).await;
}

#[gpui::test]
async fn space_held_on_send_types_nothing_into_a_reply_that_fails(cx: &mut TestAppContext) {
    let handed = Handed::Wrote(Composed::Reply, false);
    assert_a_key_held_on_send_types_nothing(cx, "space", handed).await;
}

// The same with Return, which sends as it goes down. A repeat whose release and press
// came in two batches typed a line into the review body or the reply once the send had
// ended: the composers' own hold of that Return ends at the first task the application
// runs after an Enter key-up (`Panel::return_came_up`), and one runs between the batches.
#[gpui::test]
async fn return_held_on_send_types_nothing_into_the_title_of_a_creation_that_fails(
    cx: &mut TestAppContext,
) {
    assert_a_key_held_on_send_types_nothing(cx, "enter", Handed::Creation).await;
}

#[gpui::test]
async fn return_split_on_send_types_nothing_into_a_review_that_fails(cx: &mut TestAppContext) {
    let handed = Handed::Wrote(Composed::Review, false);
    assert_a_key_held_on_send_types_nothing(cx, "enter", handed).await;
}

#[gpui::test]
async fn return_split_on_send_types_nothing_into_a_review_that_is_sent(cx: &mut TestAppContext) {
    let handed = Handed::Wrote(Composed::Review, true);
    assert_a_key_held_on_send_types_nothing(cx, "enter", handed).await;
}

#[gpui::test]
async fn return_split_on_send_types_nothing_into_a_comment_that_fails(cx: &mut TestAppContext) {
    let handed = Handed::Wrote(Composed::Comment, false);
    assert_a_key_held_on_send_types_nothing(cx, "enter", handed).await;
}

#[gpui::test]
async fn return_split_on_send_types_nothing_into_a_comment_that_is_sent(cx: &mut TestAppContext) {
    let handed = Handed::Wrote(Composed::Comment, true);
    assert_a_key_held_on_send_types_nothing(cx, "enter", handed).await;
}

#[gpui::test]
async fn return_split_on_send_types_nothing_into_a_reply_that_fails(cx: &mut TestAppContext) {
    let handed = Handed::Wrote(Composed::Reply, false);
    assert_a_key_held_on_send_types_nothing(cx, "enter", handed).await;
}

/// A Return pressed with the platform's command modifier latches nothing. On Send to
/// GitHub it sends nothing, and where the platform sends such a key no key-up, as macOS
/// does for one pressed with Command held, none follows it here either: it begins no
/// press, so the review then sent by a click hands focus to its body with nothing held,
/// and each Space typed there afterwards types. It once began a press that never ended;
/// the send's hand-off latched it, and every Space typed in the body was stopped until
/// Return had been pressed again.
#[gpui::test]
async fn a_command_return_on_send_leaves_the_body_its_keys(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let handed = Handed::Wrote(Composed::Review, true);
    let (_fixture, app, panel, cx) = handing_panel(cx, handed).await;
    let field = handed.focus(&panel, cx);
    let typed = handed.text(&panel, cx);
    const COMMAND_RETURN: &str = "cmd-enter";
    key_goes_down(cx, COMMAND_RETURN, false);
    // As the platform delivers it: its key-up, where it sends one.
    if !key_up_withheld(
        &gpui::Keystroke::parse_with_os(COMMAND_RETURN, crate::shortcuts::host_os()).unwrap(),
    ) {
        key_comes_up(cx, COMMAND_RETURN);
    }
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| !panel.pending && panel.confirm.is_some()),
        "a Command-Return on Send sends nothing"
    );
    let send = whole_in_body(cx, "github-confirm-send", "Send to GitHub");
    cx.simulate_click(send.center(), Modifiers::none());
    settle_panel(&app, cx).await;
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert!(
            !panel.pending && panel.confirm.is_none() && panel.error.is_none(),
            "the click sends the review: {:?}",
            panel.error
        );
    });
    assert!(
        field_holds(&field, cx),
        "the send hands focus to the review body"
    );
    let spaces = |text: &str| text.chars().filter(|typed| *typed == ' ').count();
    for pressed in 1..=3 {
        x11_key_down(cx, "space");
        key_comes_up(cx, "space");
        draw(cx);
        let now = handed.text(&panel, cx);
        assert!(
            now.len() == typed.len() + pressed && spaces(&now) == spaces(&typed) + pressed,
            "Space {pressed} typed in the body after the send types: {now:?}"
        );
    }
}

/// Where a held key's repeats are marked held and no release comes before the key's own,
/// as on Wayland and macOS, Space on Send to GitHub sends as it comes up, so no repeat of
/// it follows into the field: nothing is typed, and the next Space there types once.
#[gpui::test]
async fn space_held_on_send_with_marked_repeats_types_nothing_and_the_next_types_once(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let handed = Handed::Wrote(Composed::Comment, true);
    let (_fixture, app, panel, cx) = handing_panel(cx, handed).await;
    let field = handed.focus(&panel, cx);
    key_goes_down(cx, "space", false);
    for _ in 0..3 {
        key_goes_down(cx, "space", true);
        draw(cx);
    }
    assert!(panel.read_with(cx, |panel, _| !panel.pending && panel.confirm.is_some()));
    key_comes_up(cx, "space");
    settle_panel(&app, cx).await;
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert!(!panel.pending && panel.confirm.is_none() && panel.error.is_none());
    });
    assert!(cx.update(|window, _| field.is_focused(window)));
    assert_eq!(handed.text(&panel, cx), TYPED);
    x11_key_down(cx, "space");
    key_comes_up(cx, "space");
    draw(cx);
    let fresh = handed.text(&panel, cx);
    assert!(
        fresh.len() == TYPED.len() + 1 && fresh.replace(' ', "") == TYPED.replace(' ', ""),
        "the next Space types once: {fresh:?}"
    );
}

/// A key the person holds in a field they are typing in repeats there: a run of spaces
/// and a held letter in a new pull request's title, as X11 delivers them, each type every
/// repeat, with no send before them and after a creation sent by a key has failed.
#[gpui::test]
async fn a_key_held_in_the_title_repeats_there(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let handed = Handed::Creation;
    let (_fixture, app, panel, cx) = handing_panel(cx, handed).await;
    let focus = handed.focus(&panel, cx);
    let hold = |cx: &mut VisualTestContext, when: &str| {
        for (key, typed) in [("space", ' '), ("a", 'a')] {
            let before = handed.text(&panel, cx);
            x11_key_down(cx, key);
            draw(cx);
            x11_key_down(cx, key);
            draw(cx);
            x11_split_repeat(cx, key);
            x11_split_repeat(cx, key);
            key_comes_up(cx, key);
            draw(cx);
            let after = handed.text(&panel, cx);
            let count = |text: &str| text.chars().filter(|held| *held == typed).count();
            assert!(
                after.len() == before.len() + 4 && count(&after) == count(&before) + 4,
                "{when}: {key} held in the title types each repeat: {after:?}"
            );
        }
    };
    // Keep editing takes the confirmation away and leaves focus in the title.
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.confirm = None;
            cx.notify();
        });
        focus.focus(window, cx)
    });
    draw(cx);
    hold(cx, "before any send");

    // Sent by Return, which comes up before the creation fails.
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.review_submission(window, cx)));
    settle_panel(&app, cx).await;
    draw(cx);
    let send = panel
        .read_with(cx, |panel, _| {
            panel.review.buttons.kept("github-confirm-send")
        })
        .expect("Send to GitHub");
    cx.update(|window, cx| send.focus(window, cx));
    draw(cx);
    x11_key_down(cx, "enter");
    key_comes_up(cx, "enter");
    settle_panel(&app, cx).await;
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert!(
            !panel.pending && panel.error.is_some(),
            "the creation fails"
        );
    });
    cx.update(|window, cx| focus.focus(window, cx));
    draw(cx);
    hold(cx, "after a failed send");
}

/// A key held on Send to GitHub across a send that fails types nothing into the field
/// focus comes back to from the failure's line. The failure takes focus to its line, which
/// takes no text, and the press that sent stays latched across the line for as long as its
/// key is down: when `back` brings focus into the field Send handed it to as the send
/// started, `key`'s repeats, alone and split as X11 delivers them, change nothing of it.
/// Once the key has come up, a fresh press there types once.
async fn assert_a_key_held_past_a_failures_line_types_nothing(
    cx: &mut TestAppContext,
    key: &'static str,
    handed: Handed,
    back: Back,
) {
    use crate::tags::tests::draw;
    assert!(handed.rests_on_line(), "{handed:?} fails on the top line");
    let (_fixture, app, panel, cx) = handing_panel(cx, handed).await;
    let field = handed.focus(&panel, cx);
    let typed = handed.text(&panel, cx);
    let name = format!("{key} held on Send for {handed:?}, {back:?}");
    x11_key_down(cx, key);
    draw(cx);
    if key == "space" {
        x11_split_repeat(cx, key);
    }
    settle_panel(&app, cx).await;
    draw(cx);
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| !panel.pending && panel.error.is_some()),
        "{name}: the send fails"
    );
    assert!(
        on_failure_stop(&panel, cx),
        "{name}: the failure's line takes focus"
    );
    let hold = |cx: &mut VisualTestContext, when: &str| {
        for split in [false, false, true, false, true, true] {
            if split {
                x11_split_repeat(cx, key);
            } else {
                x11_key_down(cx, key);
                draw(cx);
            }
            assert_eq!(handed.text(&panel, cx), typed, "{name}, {when}");
        }
    };
    hold(cx, "on the failure's line");
    match back {
        Back::LineGoes => {
            cx.update(|_, cx| {
                panel.update(cx, |panel, cx| {
                    panel.error = None;
                    cx.notify();
                })
            });
            draw(cx);
            draw(cx);
        }
        Back::Tab => {
            for _ in 0..60 {
                if field_holds(&field, cx) {
                    break;
                }
                cx.simulate_keystrokes("tab");
                draw(cx);
            }
        }
    }
    assert!(
        field_holds(&field, cx),
        "{name}: focus comes back to the field"
    );
    hold(cx, "back in the field with the key still down");
    key_comes_up(cx, key);
    draw(cx);
    assert_eq!(handed.text(&panel, cx), typed, "{name}, come up");
    x11_key_down(cx, key);
    key_comes_up(cx, key);
    draw(cx);
    let fresh = handed.text(&panel, cx);
    if (key, handed) == ("enter", Handed::Creation) {
        assert_eq!(fresh, typed, "{name}: a title takes no Return");
    } else {
        let character = if key == "space" { ' ' } else { '\n' };
        let count = |text: &str| text.chars().filter(|held| *held == character).count();
        assert!(
            fresh.len() == typed.len() + 1 && count(&fresh) == count(&typed) + 1,
            "{name}: a fresh press types once: {fresh:?}"
        );
    }
    assert!(
        panel.read_with(cx, |panel, _| !panel.pending && panel.confirm.is_none()),
        "{name}: nothing is reviewed or sent again"
    );
}

#[gpui::test]
async fn space_held_past_a_failed_creations_line_types_nothing_as_the_line_goes(
    cx: &mut TestAppContext,
) {
    let (handed, back) = (Handed::Creation, Back::LineGoes);
    assert_a_key_held_past_a_failures_line_types_nothing(cx, "space", handed, back).await;
}

#[gpui::test]
async fn space_held_past_a_failed_creations_line_types_nothing_after_tab(cx: &mut TestAppContext) {
    let (handed, back) = (Handed::Creation, Back::Tab);
    assert_a_key_held_past_a_failures_line_types_nothing(cx, "space", handed, back).await;
}

#[gpui::test]
async fn return_held_past_a_failed_reviews_line_types_nothing_as_the_line_goes(
    cx: &mut TestAppContext,
) {
    let (handed, back) = (Handed::Wrote(Composed::Review, false), Back::LineGoes);
    assert_a_key_held_past_a_failures_line_types_nothing(cx, "enter", handed, back).await;
}

#[gpui::test]
async fn space_held_past_a_failed_comments_line_types_nothing_after_tab(cx: &mut TestAppContext) {
    let (handed, back) = (Handed::Wrote(Composed::Comment, false), Back::Tab);
    assert_a_key_held_past_a_failures_line_types_nothing(cx, "space", handed, back).await;
}

/// A key held on Send to GitHub across a creation whose answer told only the pull
/// request's number types nothing into the destination field. With no row to show, that
/// landing gives focus to the content the panel shows, the list's destination field, where
/// each of a held Space's repeats would type a space and the field's edit would clear the
/// list: the press that sent is latched, and the field takes none of it until the key has
/// come up. A fresh Space there then types once.
#[gpui::test]
async fn space_held_on_send_types_nothing_into_the_destination_of_a_creation_told_by_number(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    let told = (201, r#"{"number":203}"#);
    let send = review_creation(&app, &panel, &script, (13, 1480., 973.), told, true, cx).await;
    cx.update(|window, cx| {
        window.activate_window();
        send.focus(window, cx)
    });
    draw(cx);
    let destination = |cx: &mut VisualTestContext| {
        panel.read_with(cx, |panel, cx| {
            panel.destination.read(cx).value().to_string()
        })
    };
    let named = destination(cx);
    x11_key_down(cx, "space");
    draw(cx);
    x11_split_repeat(cx, "space");
    settle_panel(&app, cx).await;
    draw(cx);
    assert_eq!(
        panel
            .read_with(cx, |panel, _| panel.notice.clone())
            .as_deref(),
        Some("Pull request #203 created. Refresh PRs to open it."),
        "{:?}",
        panel.read_with(cx, |panel, _| panel.error.clone())
    );
    let field = cx.update(|_, cx| panel.read(cx).destination.read(cx).focus_handle(cx));
    assert!(
        field_holds(&field, cx),
        "the landing gives the destination field focus"
    );
    for split in [false, false, true, false, true, true] {
        if split {
            x11_split_repeat(cx, "space");
        } else {
            x11_key_down(cx, "space");
            draw(cx);
        }
        assert_eq!(destination(cx), named, "the held Space types nothing");
    }
    key_comes_up(cx, "space");
    draw(cx);
    assert_eq!(destination(cx), named, "come up");
    x11_key_down(cx, "space");
    key_comes_up(cx, "space");
    draw(cx);
    assert_eq!(
        destination(cx),
        format!("{named} "),
        "a fresh Space types once"
    );
    assert_eq!(script.asked("POST", "/pulls"), 1, "one creation was sent");
}

/// Tabs from wherever focus is until it stands on the dialog footer's Back to repository:
/// outside the body, and not on the busy row's Cancel, which the line above the body can
/// hold.
fn tab_to_the_footer(panel: &Entity<Panel>, cx: &mut VisualTestContext) {
    for _ in 0..24 {
        cx.simulate_keystrokes("tab");
        crate::tags::tests::draw(cx);
        let cancel = panel.read_with(cx, |panel, _| panel.cancel_request.handle().clone());
        let on_footer = cx.update(|window, cx| {
            let in_body = window
                .context_stack()
                .iter()
                .any(|context| context.contains(review::BODY));
            window
                .focused(cx)
                .is_some_and(|focus| focus != cancel && !in_body)
        });
        if on_footer {
            return;
        }
    }
    panic!("Tab reaches Back to repository");
}

/// A press the panel closed over ends with it: Space goes down in the panel, the panel
/// closes and the key comes up outside it; reopened, a creation sent by a click lands, and
/// the first Return on the new row opens it, once. The closed panel kept the press, the
/// landing latched it with no key down, and Return did nothing on the row until Space had
/// been pressed once.
#[gpui::test]
async fn a_press_the_panel_closed_over_holds_nothing_off_a_later_landing(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let landed = Landed::Row;
    let (_fixture, app, panel, script, cx) = creation_panel(cx, landed.rows(), "feature");
    cx.update(|window, cx| {
        window.activate_window();
        app.update(cx, |app, cx| app.open_github(window, cx))
    });
    settle_panel(&app, cx).await;
    draw(cx);
    let review = panel
        .read_with(cx, |panel, _| {
            panel.review.buttons.kept("github-review-submit")
        })
        .expect("Review submission…");
    cx.update(|window, cx| review.focus(window, cx));
    draw(cx);
    key_goes_down(cx, "space", false);
    assert!(
        panel.read_with(cx, |panel, _| panel.held.borrow().keys[1].is_some()),
        "the panel hears Space go down"
    );
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    draw(cx);
    key_comes_up(cx, "space");
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.closed && panel.confirm.is_none()),
        "the panel closed with nothing reviewed"
    );

    let (status, answer) = landed.answer();
    let at = (13, 1480., 973.);
    click_creation(&app, &panel, &script, at, (status, &answer), cx).await;
    draw(cx);
    let row = landed.focus(&panel, cx);
    assert!(cx.update(|window, _| row.is_focused(window)));
    let sent = panel.read_with(cx, |panel, _| panel.request_generation);
    landed.answer_press(&script);
    key_goes_down(cx, "enter", false);
    key_comes_up(cx, "enter");
    settle_panel(&app, cx).await;
    draw(cx);
    landed.assert_pressed_once(&panel, &script, sent, cx);
}

/// A key that comes up on the footer's Back to repository holds nothing off a later
/// landing: Return goes down on Send to GitHub, Tab takes focus to the footer while the
/// creation is sent and Return comes up there; the creation lands, and the first Space on
/// the new row opens it, once. The panel heard no key come up on its footer: the press
/// stayed recorded, the landing latched it with no key down, and Space did nothing on the
/// row until Return had been pressed once.
#[gpui::test]
async fn a_key_that_came_up_on_the_footer_holds_nothing_off_a_landing(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let landed = Landed::Row;
    let (_fixture, app, panel, script, cx) = landing_panel(cx, landed, true).await;
    let sending = app.read_with(cx, |app, _| app.operations.hold());
    key_goes_down(cx, "enter", false);
    draw(cx);
    assert!(panel.read_with(cx, |panel, _| panel.pending), "sent");
    tab_to_the_footer(&panel, cx);
    key_comes_up(cx, "enter");
    draw(cx);
    let (_, sent) = land(&app, &panel, &script, landed, sending, cx).await;
    landed.answer_press(&script);
    key_goes_down(cx, "space", false);
    key_comes_up(cx, "space");
    settle_panel(&app, cx).await;
    draw(cx);
    landed.assert_pressed_once(&panel, &script, sent, cx);
}

/// Space held on the footer's Back to repository across a creation's landing presses
/// nothing on the new row: the creation is sent by a click, Tab takes focus to the footer
/// and Space goes down there, each release of its repeats asking the panel to close, which
/// it refuses while the creation is sent; the creation lands and gives the row focus, and
/// the held key's repeats and its key-up open nothing; a fresh press after that opens the
/// row, once. The panel heard no key on its footer, so the landing found no press to hold
/// off the row.
#[gpui::test]
async fn space_held_on_the_footer_presses_nothing_on_the_row_the_creation_made(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let landed = Landed::Row;
    let (_fixture, app, panel, script, cx) = landing_panel(cx, landed, true).await;
    let sending = app.read_with(cx, |app, _| app.operations.hold());
    let send = whole_in_body(cx, "github-confirm-send", "Send to GitHub");
    cx.simulate_click(send.center(), Modifiers::none());
    draw(cx);
    assert!(panel.read_with(cx, |panel, _| panel.pending), "sent");
    tab_to_the_footer(&panel, cx);
    key_goes_down(cx, "space", false);
    draw(cx);
    x11_repeat(cx, "space");
    x11_repeat(cx, "space");
    assert!(
        panel.read_with(cx, |panel, _| panel.pending && !panel.closed),
        "the panel stays open while the creation is sent"
    );
    let (_, sent) = land(&app, &panel, &script, landed, sending, cx).await;
    for _ in 0..3 {
        x11_repeat(cx, "space");
    }
    for held in [false, true, true] {
        key_goes_down(cx, "space", held);
        draw(cx);
    }
    x11_repeat(cx, "space");
    settle_panel(&app, cx).await;
    draw(cx);
    assert_nothing_pressed(&panel, &script, sent, "Space held on the footer", cx);
    key_comes_up(cx, "space");
    draw(cx);
    settle_panel(&app, cx).await;
    draw(cx);
    assert_nothing_pressed(&panel, &script, sent, "Space come up", cx);

    landed.answer_press(&script);
    key_goes_down(cx, "space", false);
    key_comes_up(cx, "space");
    settle_panel(&app, cx).await;
    draw(cx);
    landed.assert_pressed_once(&panel, &script, sent, cx);
}

/// A key that came up with focus on nothing the window draws costs one press at most:
/// Space goes down on Send to GitHub and comes up with nothing focused, where no key-up is
/// heard and no key goes down either; the creation, sent by a click, lands with that press
/// still recorded: the next Return on the row presses nothing, and the one after it opens
/// the row. Nothing marked the press as one whose key-up may have been lost, so Return
/// did nothing on the row, however often it was pressed, until Space had been pressed once.
#[gpui::test]
async fn a_key_up_lost_with_nothing_focused_costs_one_press_at_most(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let landed = Landed::Row;
    let (_fixture, app, panel, script, cx) = landing_panel(cx, landed, true).await;
    key_goes_down(cx, "space", false);
    let send = cx.update(|window, cx| window.focused(cx)).expect("Send");
    cx.update(|window, cx| window.blur(cx));
    draw(cx);
    key_comes_up(cx, "space");
    cx.update(|window, cx| send.focus(window, cx));
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.confirm.is_some() && !panel.pending),
        "nothing was sent"
    );
    let send = whole_in_body(cx, "github-confirm-send", "Send to GitHub");
    cx.simulate_click(send.center(), Modifiers::none());
    settle_panel(&app, cx).await;
    draw(cx);
    assert_eq!(script.asked("POST", "/pulls"), 1, "one creation was sent");
    let row = landed.focus(&panel, cx);
    assert!(cx.update(|window, _| row.is_focused(window)));
    let sent = panel.read_with(cx, |panel, _| panel.request_generation);
    assert_the_second_return_opens_the_row(&app, &panel, &script, sent, cx).await;
}

/// A creation refused for an existing pull request after a pointer's click on Send to
/// GitHub leaves focus on the remedy its line names, as one sent by Return does, drawn
/// with its ring whole at 13 pt in a 461 × 490 window: Open #7 where the loaded list holds
/// the pull request, and Refresh PRs where it does not, the line whole in the body's view
/// with it, and nothing requested.
async fn assert_a_clicked_refusal_gives_its_remedy_focus(cx: &mut TestAppContext, landed: Landed) {
    let at = (13, 461., 490.);
    let name = format!("{landed:?} after a click, at 13 pt in 461 × 490");
    let (_fixture, app, panel, script, cx) = creation_panel(cx, landed.rows(), "feature");
    crate::focus_ring::sweep::prepare(&app, cx);
    click_creation(&app, &panel, &script, at, (422, github::EXISTS), cx).await;
    crate::tags::tests::draw(cx);
    let focus = landed.focus(&panel, cx);
    assert!(
        cx.update(|window, _| focus.is_focused(window)),
        "{name}: the remedy holds focus"
    );
    whole_in_body(cx, "github-error", &name);
    let control = whole_in_body(cx, landed.selector(), &name);
    assert_ringed_whole(cx, control, &name);
    assert_eq!(script.requests.lock().unwrap().len(), 5, "{name}");
}

#[gpui::test]
async fn a_clicked_refusal_gives_open_existing_focus_at_13_pt_in_a_half_tile(
    cx: &mut TestAppContext,
) {
    assert_a_clicked_refusal_gives_its_remedy_focus(cx, Landed::Open).await;
}

#[gpui::test]
async fn a_clicked_refusal_with_no_row_gives_refresh_focus_at_13_pt_in_a_half_tile(
    cx: &mut TestAppContext,
) {
    assert_a_clicked_refusal_gives_its_remedy_focus(cx, Landed::Refresh).await;
}
