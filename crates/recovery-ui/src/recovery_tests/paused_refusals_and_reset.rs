use super::*;
use ::core::prelude::v1::test;

const AMEND_TITLE: &str = "Title line\n\n";

fn amend_description(
    cx: &App,
    form: &Entity<AmendForm>,
) -> Option<Entity<gpui_kit::component::input::TextareaState>> {
    form.read(cx)
        .fields
        .as_ref()
        .map(|fields| fields.description.clone())
}

async fn amend_form_on<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    message: &str,
) -> (
    tempfile::TempDir,
    Rc<TestRecoveryHost>,
    Entity<AmendForm>,
    &'a mut gpui_kit::VisualTestContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    std::fs::write(repo.path().join("notes.txt"), "one\n").unwrap();
    git(repo.path(), &["add", "notes.txt"]);
    let file = fixture.path().join("message");
    std::fs::write(&file, message).unwrap();
    git(
        repo.path(),
        &[
            "commit",
            "--quiet",
            "--cleanup=verbatim",
            "-F",
            file.to_str().unwrap(),
        ],
    );
    std::fs::write(repo.path().join("notes.txt"), "two\n").unwrap();
    git(repo.path(), &["add", "notes.txt"]);
    let plan = Arc::new(
        repo.recovery_plan(gitturtle_core::RecoveryKind::Amend, None, None)
            .expect("amend plan"),
    );
    let (host, _root, cx) = window(cx, &repo);
    let form = cx.update(|window, cx| {
        let dyn_host: Rc<dyn RecoveryHost> = host.clone();
        let form =
            cx.new(|cx| AmendForm::new(dyn_host, Some(repo.path().to_owned()), plan, window, cx));
        let shown = form.clone();
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            build_amend_dialog(dialog, shown.clone(), window, cx)
        });
        form
    });
    draw(cx);
    (fixture, host, form, cx)
}

#[test]
fn amend_fields_preserve_description_whitespace_and_comment_lines() {
    let message = "Title\n\n  indented\n# literal description\n\n";
    let draft = split_message(message);
    assert_eq!(draft.title, "Title");
    assert_eq!(draft.description, "  indented\n# literal description\n\n");
    assert_eq!(draft.message(), message);
}

#[test]
fn legacy_single_newline_messages_split_without_losing_body_text() {
    assert_eq!(
        split_message("Title\nbody\n"),
        CommitDraft {
            title: "Title".into(),
            description: "body\n".into()
        }
    );
    assert_eq!(
        split_message("Only title"),
        CommitDraft {
            title: "Only title".into(),
            description: String::new()
        }
    );
}

#[test]
fn unchanged_amend_preserves_exact_legacy_message_and_edits_use_blank_separator() {
    let original = "Title\n  body\n# literal\n";
    let initial = split_message(original);
    assert_eq!(amended_message(original, &initial, &initial), original);
    let edited = CommitDraft {
        title: "Revised title".into(),
        description: initial.description.clone(),
    };
    assert_eq!(
        amended_message(original, &initial, &edited),
        "Revised title\n\n  body\n# literal\n"
    );
}

/// A recovery action refuses while an integration is paused from the
/// pause the window read last, which a change outside the app can end
/// unseen, as it does here: the test's local watch reports nothing,
/// like one whose read has not landed yet, or a retained tab's restored
/// pause. Review stash in an open Save changes to stash… form is
/// refused in the core's words and asks for a quiet read of the working
/// A message over what Amend can submit is not loaded: the form says so
/// where the fields would be, and its only action closes it, so nothing
/// offered can fail. Enter is that action, and starts no review.
#[gpui_kit::test]
async fn a_message_past_the_commit_limit_is_refused_in_place_of_the_editor(
    cx: &mut gpui_kit::TestAppContext,
) {
    let message = format!(
        "{AMEND_TITLE}{}",
        "x".repeat(MAX_RECOVERY_MESSAGE_BYTES + 1 - AMEND_TITLE.len())
    );
    let (_fixture, host, form, cx) = amend_form_on(cx, &message).await;
    assert!(
        form.read_with(cx, |form, _| form.fields.is_none()),
        "no editor holds any of the message"
    );
    assert_eq!(
        written::get("amend-message-too-long")
            .and_then(|said| said.node.value().map(str::to_owned))
            .as_deref(),
        Some("This commit's message is over 64 KiB, too long to edit here"),
    );
    assert!(
        cx.debug_bounds("amend-message-too-long").is_some(),
        "the notice stands in the form"
    );
    assert!(
        cx.debug_bounds("dialog-ok: Review amend").is_none(),
        "no review is offered that would fail"
    );
    assert!(
        cx.debug_bounds("dialog-ok: Close").is_some(),
        "its one action closes it"
    );
    cx.update(|window, cx| {
        window.dispatch_action(
            Box::new(gpui_kit::component::dialog::Confirm { secondary: false }),
            cx,
        )
    });
    draw(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "Enter closes it"
    );
    assert!(
        host.state.borrow().amend_submissions == 0,
        "and asks for no review"
    );
}

/// A message at the limit is loaded whole, byte for byte, and can be
/// reviewed as any other.
#[gpui_kit::test]
async fn a_message_at_the_commit_limit_loads_whole(cx: &mut gpui_kit::TestAppContext) {
    let message = format!(
        "{AMEND_TITLE}{}",
        "x".repeat(MAX_RECOVERY_MESSAGE_BYTES - AMEND_TITLE.len())
    );
    let (_fixture, _host, form, cx) = amend_form_on(cx, &message).await;
    assert_eq!(
        form.read_with(cx, |form, cx| form.message(cx)).as_deref(),
        Some(message.as_str()),
        "the whole message is the form's, unedited"
    );
    let description = cx
        .read(|cx| amend_description(cx, &form))
        .expect("its description field");
    assert_eq!(
        description.read_with(cx, |field, _| field.value().len()),
        MAX_RECOVERY_MESSAGE_BYTES - AMEND_TITLE.len(),
        "the description field holds all of it"
    );
    assert!(
        cx.debug_bounds("amend-message-too-long").is_none(),
        "no notice stands in its place"
    );
    assert!(
        cx.debug_bounds("dialog-ok: Review amend").is_some(),
        "its review is offered"
    );
}
