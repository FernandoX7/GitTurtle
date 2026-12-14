use super::*;
use ::core::prelude::v1::test;

/// Mid-merge, where the palette refuses its Edit local commits… and the
/// branch menu leaves it out, the review's Edit local commits…, beside
/// the line saying no rebase captured a series, is refused with the
/// palette's reason, in its tooltip and its accessible description, and
/// a press opens nothing: it was offered, refused only while a write
/// ran. Once the review's repository is no longer the one shown, it says
/// so, where it said to wait for a Git operation.
#[gpui::test]
async fn edit_local_commits_waits_for_a_merge_under_way(cx: &mut gpui_kit::TestAppContext) {
    use crate::native_accessibility::written;
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = series_window(cx, 0).await;
    size_to(&app, cx, 13, 1480., 973.);
    let repo = app.read_with(cx, |app, _| app.repository.clone().expect("a repository"));
    let git = |args: &[&str]| {
        let identity = [
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ];
        crate::tags::tests::git(repo.path(), &[&identity[..], args].concat());
    };
    git(&["checkout", "--quiet", "-b", "side", "main~1"]);
    std::fs::write(repo.path().join("side.txt"), "side\n").unwrap();
    git(&["add", "side.txt"]);
    git(&["commit", "--quiet", "-m", "side"]);
    git(&["checkout", "--quiet", "main"]);
    git(&["merge", "--quiet", "--no-commit", "--no-ff", "side"]);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.integration_state.is_some()),
        "a merge is under way"
    );
    let reason = cx
        .update(|window, cx| {
            app.read(cx)
                .menu_command_reason(crate::command_palette::CommandId::Rebase, window, cx)
        })
        .expect("the palette refuses Edit local commits… mid-merge");
    let _review = review_from_palette(&app, cx);
    assert_eq!(
        crate::empty_state::shown("series-empty").as_deref(),
        Some(recovery_drafts::NO_CAPTURE),
        "the review has no captured series to show"
    );
    let node = written::get("series-edit-commits")
        .expect("Edit local commits…' node is written")
        .node;
    assert!(node.is_disabled(), "the merge refuses Edit local commits…");
    assert_eq!(
        node.description(),
        Some(reason),
        "Edit local commits… says why with the palette's reason"
    );
    assert!(
        hover_shows(cx, "series-edit-commits", reason),
        "its tooltip says why"
    );
    let edit = cx
        .debug_bounds("series-edit-commits")
        .expect("Edit local commits… is drawn");
    cx.simulate_click(edit.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("load-rebase-commits").is_none()
            && cx.debug_bounds("series-focus-list").is_some(),
        "a press on the refused Edit local commits… opens nothing"
    );
    // The repository no longer the one shown.
    app.update(cx, |app, cx| {
        app.page = AppPage::Settings;
        cx.notify();
    });
    draw(cx);
    let node = written::get("series-edit-commits")
        .expect("Edit local commits…' node is written")
        .node;
    assert!(
        node.is_disabled(),
        "a repository no longer shown refuses it"
    );
    assert_eq!(
        node.description(),
        Some(NOT_SHOWN),
        "Edit local commits… says its repository is no longer shown"
    );
}

/// With a capture present, Check publication destination… is offered,
/// and Tab onto it at 18 pt in a 461 × 490 window reveals it with its
/// ring whole, below the publication fields.
#[gpui::test]
async fn check_publication_destination_draws_its_ring_whole(cx: &mut gpui_kit::TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, review, cx) = rewritten_review(
        cx,
        &[&[
            "commit",
            "--quiet",
            "--amend",
            "-m",
            "fixture notes 2, reworded",
        ]],
    )
    .await;
    crate::focus_ring::sweep::prepare(&app, cx);
    cx.simulate_resize(size(px(461.), px(490.)));
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    draw(cx);
    let check = cx.update(|_, cx| review.read(cx).body.focus("inspect-publication-remote", cx));
    for _ in 0..12 {
        if cx.update(|window, _| check.is_focused(window)) {
            break;
        }
        cx.simulate_keystrokes("tab");
        draw(cx);
    }
    assert!(
        cx.update(|window, _| check.is_focused(window)),
        "Tab reaches Check publication destination…"
    );
    crate::tags::tests::assert_rings_whole(cx, &["inspect-publication-remote"]);
    let body = cx
        .debug_bounds("rewrite-review-body")
        .expect("the body is drawn");
    let control = cx
        .debug_bounds("inspect-publication-remote")
        .expect("Check publication destination… is drawn");
    assert!(
        lies_in(control, body),
        "Check publication destination… at {control:?} is revealed in the body, {body:?}"
    );
}

/// A rebase run through Edit local commits' Start rebase is reviewed
/// from the palette, as QA-106e reviewed one: its capture is found and
/// the review lists its series, and Refresh series lists it again,
/// selecting its first row and showing it whole at 18 pt in a 461 × 490
/// half tile, where the list shows one row: with the last row selected
/// by Down before it, the reload selected row 0 and went on showing the
/// last.
#[gpui::test]
async fn a_rebase_started_in_edit_local_commits_is_reviewed_from_the_palette(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (_fixture, app, cx) = series_window(cx, 0).await;
    size_to(&app, cx, 13, 1480., 973.);
    rebase_dropping_the_second(&app, cx, "main~3").await;
    size_to(&app, cx, 18, 461., 490.);
    let review = review_from_palette(&app, cx);
    let listed = |cx: &mut gpui::VisualTestContext| {
        review.read_with(cx, |review, _| {
            (
                review.error.clone(),
                review.review.as_ref().map(|review| {
                    review
                        .rows
                        .iter()
                        .map(|row| row.change.label())
                        .collect::<Vec<_>>()
                }),
            )
        })
    };
    let (error, rows) = listed(cx);
    assert_eq!(error, None, "the captured series is read");
    let rows = rows.expect("the review lists the captured series");
    assert_eq!(rows.len(), 3, "its three original commits: {rows:?}");
    assert!(
        rows.contains(&"Dropped / unmatched"),
        "the dropped commit is listed: {rows:?}"
    );
    assert!(
        cx.debug_bounds("series-empty").is_none(),
        "a listed series draws no empty state"
    );
    cx.simulate_keystrokes("down down");
    crate::tags::tests::draw(cx);
    assert!(
        shows_only(cx, 2, rows.len()),
        "Down selects the last row and shows it alone"
    );
    // Refresh series, reached by Tab, which reveals it below the half
    // tile's fold, and pressed with Return: a click at its place there
    // reached nothing, so the series was never read again.
    let reload = cx.update(|_, cx| review.read(cx).body.focus("reload-series", cx));
    for _ in 0..6 {
        if cx.update(|window, _| reload.is_focused(window)) {
            break;
        }
        cx.simulate_keystrokes("tab");
        crate::tags::tests::draw(cx);
    }
    assert!(
        cx.update(|window, _| reload.is_focused(window)),
        "Tab moves onto Refresh series"
    );
    let read = review.read_with(cx, |review, _| review.generation);
    enter(cx, true);
    enter(cx, false);
    lands(&review, cx);
    assert_ne!(
        review.read_with(cx, |review, _| review.generation),
        read,
        "Refresh series reads the series again"
    );
    assert_eq!(
        listed(cx).1.map(|rows| rows.len()),
        Some(3),
        "Refresh series lists it again"
    );
    assert_eq!(
        review.read_with(cx, |review, _| review.selected),
        0,
        "the reload selects the series' first row"
    );
    assert!(
        shows_only(cx, 0, rows.len()),
        "the list shows the selected first row whole"
    );
}

/// QA-106e's route: the palette's review before any capture, then a
/// rebase through Edit local commits' Start rebase, the review opened
/// again and Refresh series pressed. Its series holds a commit whose
/// patch is past the per-command bound on what a read keeps (4 MiB), as
/// QA-106e's two 30 MB images were, so the capture is found but the
/// bounded review refuses the series: the review says why in the list's
/// place, where it drew an empty list with no text.
#[gpui::test]
async fn a_series_past_the_review_bound_says_why_after_its_rebase(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (_fixture, app, cx) = series_window(cx, 4_500_000).await;
    // The app's focus ring, which `says_why` finds whole.
    crate::focus_ring::sweep::prepare(&app, cx);
    size_to(&app, cx, 18, 461., 490.);
    let review = review_from_palette(&app, cx);
    says_why(&review, cx, &UNCAPTURED, "before the rebase");
    cx.simulate_keystrokes("escape");
    crate::tags::tests::draw(cx);
    size_to(&app, cx, 13, 1480., 973.);
    rebase_dropping_the_second(&app, cx, "main~3").await;
    size_to(&app, cx, 18, 461., 490.);
    let review = review_from_palette(&app, cx);
    let error = review
        .read_with(cx, |review, _| review.error.clone())
        .expect("the bounded review refuses the series");
    assert_eq!(
        error,
        "This series is too large to review here: its patches pass the review's 4 MiB read \
         limit. Compare it with `git range-diff`.",
        "the capture is found and its series is past the bound"
    );
    let says = Says {
        line: &error,
        title: Some(UNREVIEWABLE),
        edit: false,
    };
    says_why(&review, cx, &says, "after the rebase");
    refresh(&review, cx, &says, "after the rebase");
    says_why(&review, cx, &says, "after Refresh series");
}
