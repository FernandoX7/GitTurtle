use super::*;
use ::core::prelude::v1::test;

/// The palette's Review rewritten branch series… in a repository with
/// no captured rebase says so in the list's place, at 13 pt in a 1,480 ×
/// 973 window and at 18 pt in a 461 × 490 half tile; QA-106e saw an
/// empty list, disabled Buttons and no text: the load's error was drawn
/// at the body's end in a scrolling box the body shrank to nothing.
/// Refresh series, pressed with Return, reads again and says so again,
/// moving nothing. Edit local commits…, offered beside the line, is
/// refused with the menu's reason while a write runs, and otherwise
/// opens the rebase form in the review's place, as the menu's item does.
#[gpui::test]
async fn the_palettes_review_says_why_it_has_no_series(cx: &mut gpui_kit::TestAppContext) {
    use crate::native_accessibility::written;
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = series_window(cx, 0).await;
    // The app's focus ring, which `says_why` finds whole.
    crate::focus_ring::sweep::prepare(&app, cx);
    for (text, width, height) in [(13, 1480., 973.), (18, 461., 490.)] {
        let at = format!("{text} pt in {width} × {height}");
        size_to(&app, cx, text, width, height);
        let review = review_from_palette(&app, cx);
        says_why(&review, cx, &UNCAPTURED, &at);
        refresh(&review, cx, &UNCAPTURED, &at);
        says_why(&review, cx, &UNCAPTURED, &format!("{at}, refreshed"));
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(
            !cx.update(|window, cx| window.has_active_dialog(cx)),
            "{at}: Escape closes the review"
        );
    }

    let _review = review_from_palette(&app, cx);
    app.update(cx, |app, _| app.operation_busy = Some("Fetching…"));
    draw(cx);
    let busy = app.read_with(cx, |app, _| app.busy_reason());
    let node = written::get("series-edit-commits")
        .expect("Edit local commits…' node is written")
        .node;
    assert!(node.is_disabled(), "a write refuses Edit local commits…");
    assert_eq!(
        node.description(),
        Some(busy),
        "Edit local commits… says why with the menu's reason"
    );
    app.update(cx, |app, _| app.operation_busy = None);
    draw(cx);
    // Tab moves onto the list, then onto the action, revealing it.
    cx.simulate_keystrokes("tab tab");
    draw(cx);
    enter(cx, true);
    enter(cx, false);
    assert!(
        cx.debug_bounds("load-rebase-commits").is_some()
            && cx.debug_bounds("series-focus-list").is_none(),
        "Edit local commits… opens the rebase form in the review's place"
    );
}

/// The palette's review opens with its first read holding the room of
/// the state it most likely lands in, no rebase captured, with Edit
/// local commits… below its line, at 18 pt in a 461 × 490 half tile:
/// where it lands there, the actions below the list stand where they
/// settle in every frame painted from open to settled (kept from nothing,
/// the reading line took one line, and the actions dropped as the state
/// landed); where it lands on the load's failure, a series past the
/// review's bound, they move once, as it lands.
#[gpui::test]
async fn the_actions_stand_still_from_open_to_settled(cx: &mut gpui_kit::TestAppContext) {
    // Where each painted frame from open to settled put the actions, and
    // where they settled; the review's read has landed.
    fn opened(
        app: &Entity<GitTurtle>,
        cx: &mut gpui::VisualTestContext,
    ) -> (Entity<SeriesBrowser>, Vec<(Pixels, bool)>, Pixels) {
        size_to(app, cx, 18, 461., 490.);
        painted_actions::watch();
        let review = review_from_palette(app, cx);
        crate::tags::tests::draw(cx);
        let painted = painted_actions::take();
        assert!(
            review.read_with(cx, |review, _| !review.pending),
            "the read lands"
        );
        assert!(
            painted.iter().any(|(_, pending)| *pending),
            "a frame drew the read under way: {painted:?}"
        );
        let settled = cx
            .debug_bounds("inspect-series-messages")
            .expect("Review messages is drawn")
            .top();
        (review, painted, settled)
    }
    let moved = |a: Pixels, b: Pixels| (a - b).abs() >= px(0.5);
    let moves = |painted: &[(Pixels, bool)]| {
        painted
            .windows(2)
            .filter(|pair| moved(pair[0].0, pair[1].0))
            .count()
    };
    {
        let (_fixture, app, cx) = series_window(cx, 0).await;
        let (review, painted, settled) = opened(&app, cx);
        assert!(
            review.read_with(cx, |review, _| review.review.is_none()
                && review.error.is_none()),
            "no rebase captured a series"
        );
        assert_eq!(
            crate::empty_state::shown("series-empty").as_deref(),
            Some(recovery_drafts::NO_CAPTURE),
            "the likely state lands"
        );
        assert!(
            painted.iter().all(|(top, _)| !moved(*top, settled)),
            "every frame from open to settled puts the actions at {settled:?}: {painted:?}"
        );
    }
    // A listed series moves them twice: once as it lands, and by the
    // ring's room a frame later, as the body reveals the list its
    // landing focuses (queued).
    for (outcome, large) in [("the load's failure", 4_500_000)] {
        let (_fixture, app, cx) = series_window(cx, large).await;
        size_to(&app, cx, 13, 1480., 973.);
        rebase_dropping_the_second(&app, cx, "main~3").await;
        let (review, painted, settled) = opened(&app, cx);
        let (failed, listed) = review.read_with(cx, |review, _| {
            (
                review.error.is_some(),
                review
                    .review
                    .as_ref()
                    .is_some_and(|review| !review.rows.is_empty()),
            )
        });
        assert_eq!(
            (failed, listed),
            (large > 0, large == 0),
            "the read lands on {outcome}"
        );
        assert!(
            moves(&painted) <= 1,
            "{outcome}: the actions move at most once from open to settled: {painted:?}"
        );
        assert!(
            painted.last().is_some_and(|(top, _)| !moved(*top, settled)),
            "{outcome}: the last frame puts them where they settle, {settled:?}: {painted:?}"
        );
    }
}
