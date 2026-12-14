use crate::tags::{
    ERROR_LINES, ERROR_TOOLTIP_BYTES, ERROR_TOOLTIP_LINES, FILTER_PLACEHOLDERS, NOT_SHOWN_REASON,
    REPORT_LINES_LAID, TagBrowser, TagForm, build_tags_dialog, error_tooltip, set_error_line,
    summary, tag_row_id,
};
use crate::test_support::{
    REPEATS, TOOLTIP_DELAY, TestRecoveryHost, TestWindowRoot, add_remotes, assert_no_scroll_cue,
    assert_room_for_rings, assert_scroll_cue, draw, enter_key, fades_in, first_frame_fades, git,
    hovered_tooltips, init_app, kit_dialog_footer_gap, logical, open_tag_details, open_tag_form,
    open_tags_browser, painted_fades, painted_popups, painted_thumb, painted_thumb_fill, rendered,
    scroll_list_to, selectors, set_interface_text_size, tagged_repository,
};
use ::core::prelude::v1::test;
use gitturtle_core::GitRepository;
use gitturtle_preview_ui::image_compare;
use gitturtle_theme::custom::contrast;
use gitturtle_ui::{
    a11y::written,
    appearance::{self, PaletteExt as _, palette},
    controls::BUSY_REASON,
    copy_feedback::test_probes::alerted,
    focus_reveal::{
        FocusReveal,
        tests::{
            Control, assert_every_frame_reveals, assert_steady, assert_tab_reveals, control,
            focus_filter,
        },
    },
    focus_ring::painted_outlines_where,
    in_frame,
    scroll_cue::{Cued as ScrollCueCued, ScrollCue, fade_reach},
};
use gpui_kit::{
    component::{WindowExt as _, scroll::Scrollbar},
    gpui::{self, MouseMoveEvent, PlatformInput},
    *,
};
use std::rc::Rc;

fn small_window_with_tags<'a>(
    cx: &'a mut TestAppContext,
    fixture: &std::path::Path,
    extra: usize,
) -> (
    GitRepository,
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    Entity<TagBrowser>,
    &'a mut VisualTestContext,
) {
    let repo = tagged_repository(fixture);
    for index in 0..extra {
        git(repo.path(), &["tag", &format!("v1.{index:02}")]);
    }
    let (host, root, browser, cx) = open_tags_browser(cx, &repo);
    (repo, host, root, browser, cx)
}

fn open_tags_list<'a>(
    cx: &'a mut TestAppContext,
    fixture: &std::path::Path,
    tags: usize,
) -> (
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    Entity<TagBrowser>,
    FocusReveal,
    &'a mut VisualTestContext,
) {
    let (_repo, host, root, browser, cx) =
        small_window_with_tags(cx, fixture, tags.saturating_sub(3));
    let list = browser.read_with(cx, |browser, _| browser.rows.clone());
    (host, root, browser, list, cx)
}

fn open_push_list<'a>(
    cx: &'a mut TestAppContext,
    fixture: &std::path::Path,
    remotes: usize,
) -> (
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    FocusReveal,
    &'a mut VisualTestContext,
) {
    let repo = tagged_repository(fixture);
    add_remotes(fixture, &repo, remotes);
    let tag = repo.tags().unwrap().tags[0].clone();
    let (host, root, list, cx) = open_tag_details(cx, &repo, &tag);
    (host, root, list, cx)
}

fn create_lightweight_tag<'a>(
    cx: &'a mut TestAppContext,
    fixture: &std::path::Path,
) -> (
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    Entity<TagForm>,
    &'a mut VisualTestContext,
) {
    let repo = tagged_repository(fixture);
    let (host, root, form, cx) = open_tag_form(cx, &repo, "HEAD");
    cx.simulate_resize(size_of(1480., 980.));
    cx.update(|window, cx| {
        form.update(cx, |form, _| form.annotated = false);
        window.refresh();
    });
    draw(cx);
    (host, root, form, cx)
}

fn size_of(width: f32, height: f32) -> Size<Pixels> {
    size(px(width), px(height))
}

fn tag_rows(repo: &GitRepository) -> Vec<Control> {
    repo.tags()
        .expect("the tags")
        .tags
        .iter()
        .enumerate()
        .map(|(index, tag)| (tag_row_id(tag), &*format!("tag-row-{index}").leak()))
        .collect()
}

fn ring_on(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    let Some(control) = cx.debug_bounds(selector) else {
        return false;
    };
    let ring =
        control.dilate(appearance::BUTTON_FOCUS_RING.gap + appearance::BUTTON_FOCUS_RING.width);
    let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    painted_outlines_where(cx, |color| {
        color.a > 0.
            && Hsla {
                a: accent.a,
                ..color
            } == accent
    })
    .into_iter()
    .any(|outline| {
        outline.drawn
            && [
                (outline.bounds.left(), ring.left()),
                (outline.bounds.top(), ring.top()),
                (outline.bounds.right(), ring.right()),
                (outline.bounds.bottom(), ring.bottom()),
            ]
            .into_iter()
            .all(|(drawn, expected)| (drawn - expected).abs() <= px(0.5))
    })
}

#[test]
fn an_error_tooltip_is_cut_between_whole_grapheme_clusters() {
    use gitturtle_theme::text_cut::test_support::{CLUSTERS, assert_whole_prefix};
    for (case, cluster) in CLUSTERS {
        for inside in 1..cluster.len() {
            let report = format!("{}{cluster}tail", "a".repeat(ERROR_TOOLTIP_BYTES - inside));
            let shown = error_tooltip(&report);
            let kept = shown.strip_suffix('…').expect("a cut tooltip");
            assert_whole_prefix(&report, kept, case);
            assert_eq!(kept.len(), ERROR_TOOLTIP_BYTES - inside, "{case}");
        }
    }
}

#[gpui::test]
fn dialog_footer_gap_is_the_kits(cx: &mut TestAppContext) {
    assert_eq!(kit_dialog_footer_gap(cx), crate::tags::DIALOG_FOOTER_GAP);
}

#[gpui::test]
async fn tag_browser_keeps_room_for_every_focus_ring(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let (host, root, _browser, cx) = open_tags_browser(cx, &repo);
    assert_room_for_rings(
        cx,
        &host,
        &root,
        &["create-tag", "tag-row-0", "tag-row-2"],
        &["tags-dialog-title", "tag-list-summary", "tag-row-1"],
    );
}

#[gpui::test]
async fn tag_inspector_keeps_room_for_every_push_ring(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    for remote in ["origin", "upstream"] {
        let bare = fixture.path().join(format!("{remote}.git"));
        git(
            fixture.path(),
            &["init", "--quiet", "--bare", bare.to_str().unwrap()],
        );
        git(
            repo.path(),
            &["remote", "add", remote, bare.to_str().unwrap()],
        );
    }
    let tag = repo.tags().unwrap().tags[0].clone();
    let (host, root, _list, cx) = open_tag_details(cx, &repo, &tag);
    assert_room_for_rings(
        cx,
        &host,
        &root,
        &["push-tag-remote-0", "push-tag-remote-1"],
        &[
            "tag-inspector-title",
            "tag-target-identity",
            "tag-push-heading",
            "tag-push-consequences",
        ],
    );
}

#[gpui::test]
async fn a_long_error_line_keeps_three_lines(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (_host, _root, form, cx) = create_lightweight_tag(cx, fixture.path());
    let report = (1..=40)
        .map(|line| format!("remote: hook line {line} declined the tag"))
        .collect::<Vec<_>>()
        .join("\n");
    cx.update(|window, cx| {
        form.update(cx, |form, cx| {
            set_error_line(&mut form.error, report.clone(), window, cx);
            cx.notify();
        })
    });
    written::forget();
    draw(cx);
    let (line, size) = cx.update(|window, _| {
        (
            image_compare::text_line(appearance::ui_text(12.), window),
            window.viewport_size(),
        )
    });
    let drawn = rendered(cx, "tag-preparation-error");
    assert!(
        drawn.size.height <= line * ERROR_LINES as f32 + px(0.5),
        "{drawn:?} keeps {ERROR_LINES} lines of {line:?}"
    );
    let review = rendered(cx, "review-tag");
    assert!(
        review.top() >= drawn.bottom() && review.bottom() <= size.height,
        "Review tag {review:?} lies whole in the window, beneath the line {drawn:?}"
    );
    let value =
        written::get("tag-preparation-error").and_then(|line| line.node.value().map(str::to_owned));
    assert_eq!(value.as_deref(), Some(report.as_str()), "its whole text");
    assert_eq!(
        hovered_tooltips(cx, "tag-preparation-error"),
        1,
        "its tooltip"
    );
    cx.update(|window, cx| {
        form.update(cx, |form, cx| {
            set_error_line(&mut form.error, "Tag v9.0 already exists", window, cx);
            cx.notify();
        })
    });
    draw(cx);
    assert_eq!(
        hovered_tooltips(cx, "tag-preparation-error"),
        0,
        "a whole line has no tooltip"
    );
}

#[gpui::test]
async fn a_one_step_resize_answers_the_error_lines_next_hover(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (_host, root, form, cx) = create_lightweight_tag(cx, fixture.path());
    let report = (1..=3)
        .map(|line| format!("remote: hook line {line} refused the tag for its annotation policy"))
        .collect::<Vec<_>>()
        .join("\n");
    cx.update(|window, cx| {
        form.update(cx, |form, cx| {
            set_error_line(&mut form.error, report.clone(), window, cx);
            cx.notify();
        })
    });
    draw(cx);
    let frames = |cx: &mut VisualTestContext| root.read_with(cx, |root, _| root.draw_count);
    let hovered = |cx: &mut VisualTestContext| {
        let before = painted_popups(cx);
        let line = rendered(cx, "tag-preparation-error");
        cx.simulate_mouse_move(line.center(), None, Modifiers::default());
        cx.executor().advance_clock(TOOLTIP_DELAY);
        cx.run_until_parked();
        let shown = painted_popups(cx)
            .into_iter()
            .filter(|popup| !before.contains(popup))
            .count();
        cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
        cx.executor().advance_clock(TOOLTIP_DELAY);
        cx.run_until_parked();
        shown
    };
    let lines = |cx: &mut VisualTestContext| {
        let width = rendered(cx, "tag-preparation-error").size.width;
        cx.update(|window, _| {
            image_compare::wrapped_lines(&report, appearance::ui_text(12.), width, window)
        })
    };
    let resize = |cx: &mut VisualTestContext, width: f32| {
        let before = frames(cx);
        cx.simulate_resize(size(px(width), px(980.)));
        assert_eq!(
            frames(cx) - before,
            1,
            "the resize to {width} px draws one frame"
        );
    };
    assert_eq!(lines(cx), ERROR_LINES, "whole in the wide window");
    assert_eq!(hovered(cx), 0, "whole, no tooltip");
    resize(cx, 461.);
    assert!(lines(cx) > ERROR_LINES, "cut in the narrow window");
    assert_eq!(
        hovered(cx),
        1,
        "cut in one step, the next hover shows its tooltip"
    );
    resize(cx, 1480.);
    assert_eq!(lines(cx), ERROR_LINES, "whole again");
    assert_eq!(
        hovered(cx),
        0,
        "whole in one step, the next hover shows none"
    );
}

#[gpui::test]
async fn a_long_report_is_measured_in_bounded_work_through_a_live_resize(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (_host, _root, form, cx) = create_lightweight_tag(cx, fixture.path());
    let one_line = "remote: declined ".repeat(16 * 1024 / 17);
    let many_lines = (1..=550)
        .map(|line| format!("remote: hook line {line} declined"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(one_line.len() > 16_000 && many_lines.len() > 16_000);
    const WIDTHS: [f32; 7] = [600., 580., 560., 540., 520., 500., 461.];
    for (report, most) in [(&one_line, ERROR_LINES + 1), (&many_lines, 0)] {
        cx.simulate_resize(size(px(1480.), px(980.)));
        cx.update(|window, cx| {
            form.update(cx, |form, cx| {
                set_error_line(&mut form.error, report.clone(), window, cx);
                cx.notify();
            })
        });
        draw(cx);
        REPORT_LINES_LAID.set((0, 0));
        for width in WIDTHS {
            cx.simulate_resize(size(px(width), px(980.)));
        }
        let (measured, laid) = REPORT_LINES_LAID.get();
        let lines = report.lines().count();
        assert!(
            laid <= measured * most,
            "{lines} lines: {laid} lines laid out for {measured} widths"
        );
        assert!(
            most == 0 || measured >= WIDTHS.len() - 1,
            "{lines} lines: measured at {measured} of the {} widths",
            WIDTHS.len()
        );
        assert_eq!(
            hovered_tooltips(cx, "tag-preparation-error"),
            1,
            "{lines} lines: cut, its tooltip"
        );
    }
}

#[gpui::test]
async fn a_change_during_the_hover_delay_is_answered_by_the_frame_drawn_last(
    cx: &mut TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let (_host, _root, form, cx) = create_lightweight_tag(cx, fixture.path());
    let set = |cx: &mut VisualTestContext, report: &str| {
        cx.update(|window, cx| {
            form.update(cx, |form, cx| {
                set_error_line(&mut form.error, report, window, cx);
                cx.notify();
            })
        });
        draw(cx);
    };
    let lines = |cx: &mut VisualTestContext, report: &str| {
        let width = rendered(cx, "tag-preparation-error").size.width;
        cx.update(|window, _| {
            image_compare::wrapped_lines(report, appearance::ui_text(12.), width, window)
        })
    };
    let hovered = |cx: &mut VisualTestContext, change: &dyn Fn(&mut VisualTestContext)| {
        let line = rendered(cx, "tag-preparation-error");
        cx.simulate_mouse_move(line.center(), None, Modifiers::default());
        change(cx);
        cx.executor().advance_clock(TOOLTIP_DELAY);
        cx.run_until_parked();
        let shown = painted_popups(cx).len();
        cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
        cx.executor().advance_clock(TOOLTIP_DELAY);
        cx.run_until_parked();
        shown as isize - painted_popups(cx).len() as isize
    };
    let text = |cx: &mut VisualTestContext, size: u8| {
        cx.update(|window, cx| appearance::apply_text_sizes(size, 12, window, cx));
        draw(cx);
    };

    let three = (1..=3)
        .map(|line| format!("remote: line {line} {}", "x".repeat(50)))
        .collect::<Vec<_>>()
        .join("\n");
    set(cx, &three);
    assert_eq!(lines(cx, &three), ERROR_LINES, "whole at 13 pt");
    assert_eq!(hovered(cx, &|_| ()), 0, "whole at 13 pt, no tooltip");
    text(cx, 18);
    assert!(lines(cx, &three) > ERROR_LINES, "cut at 18 pt");
    text(cx, 13);
    assert_eq!(
        hovered(cx, &|cx| text(cx, 18)),
        1,
        "grown to 18 pt during the delay, the hover shows its tooltip"
    );

    text(cx, 13);
    let forty = (1..=40)
        .map(|line| format!("remote: hook line {line} declined the tag"))
        .collect::<Vec<_>>()
        .join("\n");
    set(cx, "Tag v9.0 already exists");
    assert_eq!(hovered(cx, &|_| ()), 0, "a one-line report, no tooltip");
    assert_eq!(
        hovered(cx, &|cx| set(cx, &forty)),
        1,
        "replaced by a cut report during the delay, the hover shows its tooltip"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

#[gpui::test]
async fn a_tooltip_shown_through_a_resize_stays_until_the_pointer_moves_off(
    cx: &mut TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let (_host, _root, form, cx) = create_lightweight_tag(cx, fixture.path());
    let report = (1..=3)
        .map(|line| format!("remote: line {line} {}", "x".repeat(50)))
        .collect::<Vec<_>>()
        .join("\n");
    cx.update(|window, cx| {
        form.update(cx, |form, cx| {
            set_error_line(&mut form.error, report.clone(), window, cx);
            cx.notify();
        })
    });
    let rests = std::rc::Rc::new(std::cell::Cell::new(None::<Point<Pixels>>));
    let _kept = cx.update(|window, cx| {
        let rests = rests.clone();
        let watcher = cx.new(|_| ());
        let observing = watcher.update(cx, |_, cx| {
            cx.observe_window_bounds(window, move |_, window, cx| {
                if let Some(position) = rests.get() {
                    window.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position,
                            modifiers: Modifiers::default(),
                            pressed_button: None,
                        }),
                        cx,
                    );
                }
            })
        });
        (watcher, observing)
    });
    let resize = |cx: &mut VisualTestContext, width: f32| {
        cx.simulate_resize(size(px(width), px(980.)));
        rendered(cx, "tag-preparation-error")
    };
    let cut = |cx: &mut VisualTestContext, line: Bounds<Pixels>| {
        cx.update(|window, _| {
            image_compare::wrapped_lines(&report, appearance::ui_text(12.), line.size.width, window)
                > ERROR_LINES
        })
    };
    let resting = |cx: &mut VisualTestContext| {
        cx.executor().advance_clock(TOOLTIP_DELAY * 2);
        cx.run_until_parked();
        draw(cx);
        painted_popups(cx).len()
    };
    let wide = resize(cx, 560.);
    draw(cx);
    let narrow = resize(cx, 540.);
    draw(cx);
    assert!(
        !cut(cx, wide) && cut(cx, narrow),
        "{wide:?} whole, {narrow:?} cut"
    );
    let shared = wide.intersect(&narrow);
    let pointer = point(shared.left() + px(40.), shared.center().y);
    assert!(
        shared.contains(&pointer),
        "{wide:?} and {narrow:?} share {pointer:?}"
    );
    let away = point(px(-1.), px(-1.));
    let rest = |cx: &mut VisualTestContext, at: Point<Pixels>| {
        rests.set((at == pointer).then_some(at));
        cx.simulate_mouse_move(at, None, Modifiers::default());
    };

    resize(cx, 560.);
    draw(cx);
    let none = painted_popups(cx).len();
    rest(cx, pointer);
    assert_eq!(resting(cx), none, "whole, nothing shows");
    resize(cx, 540.);
    assert_eq!(
        resting(cx),
        none,
        "cut under the resting pointer, nothing shows however long it rests"
    );
    rest(cx, away);
    resting(cx);
    rest(cx, pointer);
    assert_eq!(
        resting(cx),
        none + 1,
        "moved off and back, its tooltip shows"
    );
    resize(cx, 560.);
    assert_eq!(
        resting(cx),
        none + 1,
        "whole under the resting pointer, its tooltip stays"
    );
    rest(cx, away);
    assert_eq!(resting(cx), none, "moved off, it goes");
    rest(cx, pointer);
    assert_eq!(resting(cx), none, "and back, none shows");
}

#[test]
fn an_error_tooltip_shows_the_reports_first_lines() {
    let report = (1..=40)
        .map(|line| format!("line {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    let shown = error_tooltip(&report);
    assert_eq!(shown.lines().count(), ERROR_TOOLTIP_LINES);
    assert!(
        shown.starts_with("line 1\n") && shown.ends_with("line 12…"),
        "{shown:?}"
    );
    let long = "x".repeat(4 * ERROR_TOOLTIP_BYTES);
    let shown = error_tooltip(&long);
    assert_eq!(shown.len(), ERROR_TOOLTIP_BYTES + '…'.len_utf8());
    assert_eq!(
        error_tooltip("Tag v9.0 already exists"),
        "Tag v9.0 already exists"
    );
}

#[gpui::test]
async fn create_tags_failure_is_said_as_its_line_appears(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (host, _root, form, cx) = create_lightweight_tag(cx, fixture.path());
    cx.update(|window, cx| {
        form.update(cx, |form, cx| {
            form.name
                .update(cx, |name, cx| name.set_value("v0.1", window, cx))
        })
    });
    draw(cx);
    assert_eq!(alerted(cx), None, "nothing is said before a press");
    let press = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| form.update(cx, |form, cx| form.submit(window, cx)));
    };
    press(cx);
    host.drain_operations();
    cx.executor().run_until_parked();
    draw(cx);
    let error = form
        .read_with(cx, |form, _| form.error.clone())
        .expect("a taken name fails the read");
    assert!(
        cx.debug_bounds("tag-preparation-error").is_some(),
        "the line stands in place"
    );
    let (first, said) = alerted(cx).expect("the frame that draws the line says it");
    assert_eq!(said, error);
    draw(cx);
    draw(cx);
    assert_eq!(
        alerted(cx).map(|(id, _)| id),
        Some(first.clone()),
        "drawing the line again says nothing more"
    );
    press(cx);
    host.drain_operations();
    cx.executor().run_until_parked();
    draw(cx);
    let (second, said) = alerted(cx).expect("refused again, it is said again");
    assert!(
        second != first && said == error,
        "a fresh node says the same failure again"
    );
}

#[test]
fn the_summary_counts_one_tag_in_the_singular() {
    assert!(summary(1).starts_with("1 local tag · "), "{}", summary(1));
    assert!(summary(3).starts_with("3 local tags · "), "{}", summary(3));
}

#[gpui::test]
async fn tags_text_starts_at_the_filters_inset(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (_repo, _host, root, browser, cx) = small_window_with_tags(cx, fixture.path(), 0);
    let query = browser.read_with(cx, |browser, _| browser.query.clone());
    for (width, height) in [(1480., 980.), (461., 490.)] {
        for size in [13, 18] {
            cx.simulate_resize(size_of(width, height));
            set_interface_text_size(cx, &root, size);
            let at = format!("{size} pt in {width} × {height}");
            let filter = cx.read(|cx| query.read(cx).input_bounds().left());
            for selector in ["tags-dialog-title", "tag-list-summary", "tag-row-text-0"] {
                let start = rendered(cx, selector).left();
                assert!(
                    (start - filter).abs() < px(0.01),
                    "{at}: {selector} starts at {start:?}, the filter's text at {filter:?}"
                );
            }
            let row = rendered(cx, "tag-row-text-0");
            assert!(
                row.size.width > px(100.),
                "{at}: the row's name {row:?} fills its row from the inset"
            );
            let (shown, room) = cx.read(|cx| {
                let query = query.read(cx);
                (
                    query.presentation().placeholder().clone(),
                    query.text_bounds().map(|bounds| bounds.size.width),
                )
            });
            let expected = if width < 1000. && size == 18 {
                "Filter tags…"
            } else {
                FILTER_PLACEHOLDERS[0]
            };
            assert_eq!(shown.as_ref(), expected, "{at}: in a field {room:?} wide");
        }
    }
    set_interface_text_size(cx, &root, appearance::DEFAULT_INTERFACE_TEXT_SIZE);
}

#[gpui::test]
async fn tab_reveals_every_tag_row(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (repo, host, _root, browser, cx) = small_window_with_tags(cx, fixture.path(), 27);
    let list = browser.read_with(cx, |browser, _| browser.rows.clone());

    let rows = tag_rows(&repo);
    assert_eq!(rows.len(), 30);
    focus_filter(cx, &list, &rows[0]);
    assert_tab_reveals(cx, &list, "tags-list", &rows);
    host.set_busy(Some("Testing"));
    assert_steady(cx, &list, "tags-list", &rows);
}

#[gpui::test]
async fn tags_reveal_rows_in_the_frame_that_draws_focus(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (repo, _host, _root, browser, cx) = small_window_with_tags(cx, fixture.path(), 27);
    let list = browser.read_with(cx, |browser, _| browser.rows.clone());

    let rows = tag_rows(&repo);
    assert_eq!(rows.len(), 30);
    focus_filter(cx, &list, &rows[0]);
    assert_every_frame_reveals(cx, &list, "tags-list", &rows);
}

#[gpui::test]
async fn focus_stays_on_its_tag_as_tags_come_in_above_it(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (repo, _host, _root, browser, cx) = small_window_with_tags(cx, fixture.path(), 6);
    let list = browser.read_with(cx, |browser, _| browser.rows.clone());
    let filter = browser.read_with(cx, |browser, _| browser.query.clone());
    let set_filter = |text: &'static str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| filter.update(cx, |input, cx| input.set_value(text, window, cx)));
        draw(cx);
    };
    let tags = repo.tags().expect("the tags").tags;
    assert_eq!(tags[5].name, "v1.02", "v1.02 is listed sixth");

    set_filter("v1.0", cx);
    for _ in 0..4 {
        if ring_on(cx, "tag-row-0") {
            break;
        }
        cx.simulate_keystrokes("tab");
        draw(cx);
    }
    assert!(ring_on(cx, "tag-row-0"), "Tab reaches the narrowed list");
    cx.simulate_keystrokes("tab tab");
    draw(cx);
    assert!(
        ring_on(cx, "tag-row-2"),
        "the ring is on the third row, v1.02"
    );

    set_filter("", cx);
    assert!(
        ring_on(cx, "tag-row-5"),
        "the ring stays on v1.02, now sixth"
    );
    assert!(!ring_on(cx, "tag-row-2"), "and leaves the third row, v0.2");
    assert_eq!(
        cx.update(|window, _| list.focused(window)),
        Some(tag_row_id(&tags[5])),
        "focus is v1.02's"
    );
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(ring_on(cx, "tag-row-6"), "and Tab goes on to v1.03");
}

#[gpui::test]
async fn tab_reveals_every_push_destination(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let remotes = 10;
    add_remotes(fixture.path(), &repo, remotes);
    let tag = repo.tags().unwrap().tags[0].clone();
    let (host, _root, list, cx) = open_tag_details(cx, &repo, &tag);

    let pushes: Vec<_> = (0..remotes)
        .map(|index| control("push-tag-remote", index))
        .collect();
    focus_filter(cx, &list, &pushes[0]);
    assert_tab_reveals(cx, &list, "tag-remote-list", &pushes);
    host.set_busy(Some("Testing"));
    assert_steady(cx, &list, "tag-remote-list", &pushes);
}

#[gpui::test]
async fn return_in_the_filter_chooses_once_per_press_and_keeps_tags_open(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (host, _root, browser, _, cx) = open_tags_list(cx, fixture.path(), 3);
    let filter = browser.read_with(cx, |browser, _| browser.query.clone());
    let open = |cx: &mut VisualTestContext| cx.debug_bounds("tags-list").is_some();
    let kept = |cx: &mut VisualTestContext, at: &str, text: &str| {
        assert!(open(cx), "{at}: Tags stays open");
        cx.update(|window, cx| {
            let field = filter.read(cx);
            assert!(
                field.focus_handle(cx).is_focused(window),
                "{at}: focus stays in the filter"
            );
            assert_eq!(field.value().as_ref(), text, "{at}: the filter is kept");
        });
        assert!(
            host.state.borrow().inspected_tags.is_empty(),
            "{at}: no tag is inspected"
        );
    };
    let busy = |cx: &mut VisualTestContext, busy: bool| {
        {
            let mut state = host.state.borrow_mut();
            state.operation_busy = busy.then_some("Testing");
            state.operation_shown = None;
        }
        cx.update(|window, _| window.refresh());
        draw(cx);
    };
    let filter_by = |cx: &mut VisualTestContext, text: &'static str| {
        cx.update(|window, cx| {
            filter.update(cx, |input, cx| input.set_value(text, window, cx));
            filter.read(cx).focus_handle(cx).focus(window, cx);
        });
        draw(cx);
    };
    filter_by(cx, "");
    busy(cx, true);
    let mut said: Option<(ElementId, String)> = None;
    for press in ["the first press", "a new press after the key-up"] {
        enter_key(cx, Some(false));
        draw(cx);
        kept(cx, press, "");
        let alert = alerted(cx).expect("the refusal is said");
        assert_eq!(alert.1, BUSY_REASON, "{press}: it says why");
        assert!(
            said.as_ref().is_none_or(|said| said.0 != alert.0),
            "{press}: said afresh"
        );
        assert!(
            host.state.borrow().operation_shown.is_some(),
            "{press}: the busy look shows at once"
        );
        for (repeat, events) in REPEATS {
            for down in events {
                enter_key(cx, *down);
            }
            draw(cx);
            let at = format!("{press}, {repeat}");
            kept(cx, &at, "");
            assert_eq!(
                alerted(cx),
                Some(alert.clone()),
                "{at}: nothing more is said"
            );
        }
        enter_key(cx, None);
        draw(cx);
        said = Some(alert);
    }
    filter_by(cx, "no-such-tag");
    enter_key(cx, Some(false));
    draw(cx);
    kept(cx, "no match", "no-such-tag");
    assert_eq!(alerted(cx), said, "no match: nothing is said");
    enter_key(cx, None);
    draw(cx);

    filter_by(cx, "");
    busy(cx, false);
    enter_key(cx, Some(false));
    assert_eq!(
        host.state.borrow().inspected_tags.len(),
        1,
        "after the write, a press inspects the first match"
    );
    enter_key(cx, None);
    draw(cx);
    assert!(!open(cx), "Tags gives way to the tag it inspects");

    host.state.borrow_mut().inspected_tags.clear();
    let repo = host.state.borrow().repository.clone().expect("repo");
    let list = repo.tags().expect("tags");
    let committed = repo.branches().is_ok_and(|b| !b.is_empty()) || !list.tags.is_empty();
    let browser = cx.update(|window, cx| {
        let dyn_host: Rc<dyn crate::host::RecoveryHost> = host.clone();
        let browser = cx.new(|cx| {
            TagBrowser::new(
                dyn_host,
                Some(repo.path().to_owned()),
                list,
                committed,
                window,
                cx,
            )
        });
        let shown = browser.clone();
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            build_tags_dialog(dialog, shown.clone(), window, cx)
        });
        browser
    });
    draw(cx);
    let filter = browser.read_with(cx, |browser, _| browser.query.clone());
    cx.update(|window, cx| filter.read(cx).focus_handle(cx).focus(window, cx));
    draw(cx);
    let done = cx.debug_bounds("dialog-ok: Done").expect("Done");
    cx.simulate_click(done.center(), gpui::Modifiers::default());
    draw(cx);
    assert!(!open(cx), "Done closes Tags");
    assert!(
        host.state.borrow().inspected_tags.is_empty()
            && host.state.borrow().operation_busy.is_none(),
        "Done inspects nothing"
    );
}

#[gpui::test]
async fn return_in_the_filter_off_its_repository_says_why_once_per_press(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (host, _root, browser, _, cx) = open_tags_list(cx, fixture.path(), 3);
    let filter = browser.read_with(cx, |browser, _| browser.query.clone());
    host.set_repository(None);
    cx.update(|window, cx| {
        filter.update(cx, |input, cx| input.set_value("v0", window, cx));
        filter.read(cx).focus_handle(cx).focus(window, cx);
    });
    draw(cx);
    let kept = |cx: &mut VisualTestContext, at: &str| {
        assert!(
            cx.debug_bounds("tags-list").is_some(),
            "{at}: Tags stays open"
        );
        cx.update(|window, cx| {
            let field = filter.read(cx);
            assert!(
                field.focus_handle(cx).is_focused(window),
                "{at}: focus stays in the filter"
            );
            assert_eq!(field.value().as_ref(), "v0", "{at}: the filter is kept");
        });
        assert!(
            cx.debug_bounds("tag-inspector-title").is_none(),
            "{at}: no inspector opens"
        );
        assert!(
            host.state.borrow().inspected_tags.is_empty()
                && host.state.borrow().operation_busy.is_none(),
            "{at}: no tag is read"
        );
        assert!(
            host.state.borrow().operation_shown.is_none(),
            "{at}: no busy look shows"
        );
    };
    assert_eq!(alerted(cx), None, "nothing is said before the press");
    let mut said: Option<(ElementId, String)> = None;
    for press in ["the first press", "a new press after the key-up"] {
        enter_key(cx, Some(false));
        draw(cx);
        kept(cx, press);
        let alert = alerted(cx).expect("the refusal is drawn");
        assert_eq!(alert.1, NOT_SHOWN_REASON, "{press}: it says why");
        assert!(
            said.as_ref().is_none_or(|said| said.0 != alert.0),
            "{press}: said afresh"
        );
        for (repeat, events) in REPEATS {
            for down in events {
                enter_key(cx, *down);
            }
            draw(cx);
            let at = format!("{press}, {repeat}");
            kept(cx, &at);
            assert_eq!(
                alerted(cx),
                Some(alert.clone()),
                "{at}: nothing more is said"
            );
        }
        enter_key(cx, None);
        draw(cx);
        said = Some(alert);
    }
}

/// A list `height` tall that keeps `room` around its `rows` rows, each
/// 20 px tall, cued by [`ScrollCue`] as the app's lists are. Tests find
/// it as `cued-list`, its rows as `cued-row-<n>` and its scrollbar, while
/// it is drawn, as `cued-list/scrollbar`.
struct Cued {
    scroll: ScrollHandle,
    height: Pixels,
    room: Pixels,
    rows: usize,
    /// Whether its owner decided it overflows ([`ScrollCue::decided`]).
    decided: Option<bool>,
}

impl Render for Cued {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let cue = ScrollCue::new(&self.scroll, self.room);
        let cue = match self.decided {
            Some(overflows) => cue.decided(overflows),
            None => cue,
        };
        let observe = cue.observe(|_, _, _| {});
        let list = div()
            .id("cued-list")
            .debug_selector(|| "cued-list".into())
            .h(self.height)
            .p(self.room)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children((0..self.rows).map(|row| {
                div()
                    .debug_selector(move || format!("cued-row-{row}"))
                    .h(px(20.))
                    .child(format!("Row {row}"))
            }));
        div().w(px(200.)).child(
            cue.list(list, "cued-list/scrollbar")
                .on_children_prepainted(observe),
        )
    }
}

/// A window drawing a [`Cued`] list `height` tall with `rows` rows and
/// `room` around them, in the Midnight palette.
fn cued_window(
    cx: &mut gpui_kit::TestAppContext,
    height: f32,
    room: Pixels,
    rows: usize,
) -> (Entity<Cued>, &mut VisualTestContext) {
    init_app(cx);
    let (list, cx) = cx.add_window_view(|_, _| Cued {
        scroll: ScrollHandle::new(),
        height: px(height),
        room,
        rows,
        decided: None,
    });
    draw(cx);
    (list, cx)
}

/// A list with `rows` rows, 20 px each on a fill of their own, and a
/// 1 px divider below it, in the `height` its owner gives the two, as
/// File History's header keeps them: the owner sizes what
/// [`ScrollCue::list`] returns, that height less the divider, and draws
/// the divider beside it ([`ScrollCue::divider`]). Tests find the list as
/// `owned-list` and its scrollbar, while it is drawn, as
/// `owned-list/scrollbar`.
struct Owned {
    scroll: ScrollHandle,
    height: Pixels,
    rows: usize,
}

/// The rows' fill in [`Owned`].
const OWNED_ROW: u32 = 0x3a5f8a;
/// The divider's colour in [`Owned`].
const OWNED_DIVIDER: u32 = 0xc04040;

impl Render for Owned {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let cue = ScrollCue::new(&self.scroll, Pixels::ZERO);
        let observe = cue.observe(|_, _, _| {});
        let list = div()
            .id("owned-list")
            .debug_selector(|| "owned-list".into())
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .children((0..self.rows).map(|row| {
                div()
                    .flex_shrink_0()
                    .h(px(20.))
                    .bg(rgb(OWNED_ROW))
                    .child(format!("Row {row}"))
            }));
        let divider = ScrollCue::divider_height(window);
        div()
            .w(px(200.))
            .h(px(400.))
            .flex()
            .flex_col()
            .child(
                cue.list(list, "owned-list/scrollbar")
                    .on_children_prepainted(observe)
                    .h(self.height - divider)
                    .flex_none(),
            )
            .child(ScrollCue::divider(rgb(OWNED_DIVIDER)))
    }
}

/// Where an [`Owned`] list's divider begins, its owner's `height` less
/// the divider, at the window's scale.
fn owned_divider_top(cx: &mut VisualTestContext, height: Pixels) -> Pixels {
    height - cx.update(|window, _| ScrollCue::divider_height(window))
}

/// A divider beside a cued list takes nothing from its scroll: three
/// 20 px rows in the 60 px their owner gives the list and a 1 px divider
/// below it scroll by the divider's height at scales 1, 1.5 and 2, 1 px,
/// one device pixel (0.67 px) and 1 px, as they did while the cue's own
/// column carried the divider. Carried by the list, the divider lay
/// inside the bounds GPUI takes the list's reach from, and the rows
/// scrolled none.
#[gpui::test]
fn a_divider_beside_a_cued_list_takes_nothing_from_its_scroll(cx: &mut gpui_kit::TestAppContext) {
    init_app(cx);
    let scroll = ScrollHandle::new();
    let (_list, cx) = cx.add_window_view(|_, _| Owned {
        scroll: scroll.clone(),
        height: px(60.),
        rows: 3,
    });
    for scale in [1., 1.5, 2.] {
        cx.update(|window, _| window.set_scale_factor(scale));
        draw(cx);
        let edge = owned_divider_top(cx, px(60.));
        let list = scroll.bounds();
        assert!(
            (list.bottom() - edge).abs() < px(0.01),
            "at scale {scale}, the list {list:?} ends where its divider begins, {edge:?}"
        );
        let reach = scroll.max_offset().y;
        let divider = px(60.) - edge;
        assert!(
            (reach - divider).abs() < px(0.01),
            "at scale {scale}, three 20 px rows in 60 px with a {divider:?} divider \
                 scroll {reach:?}, the divider's height"
        );
    }
}

/// What a cued list holds besides its rows is drawn over it, laid out in
/// a root of its own (`Cued`'s `ParentElement`), so a debug build refuses
/// a `div`, an identified `div` or a `canvas` given to it that is not
/// absolutely positioned, which would stand below the cue's scrollbar in
/// that root's column, whether given as it is or made an element first,
/// which `child` wraps once more, and takes one that is, as the Working
/// body's ring along its edge is (`workspace::list_edge`), and an
/// element whose place it cannot read, a text.
#[test]
fn a_cued_list_refuses_what_is_not_placed_over_it() {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    type Add = dyn Fn(ScrollCueCued<Div>) -> ScrollCueCued<Div>;
    let scroll = ScrollHandle::new();
    let refused = |add: &Add| {
        let cue = ScrollCue::new(&scroll, px(0.));
        catch_unwind(AssertUnwindSafe(|| {
            drop(add(cue.around(div(), "refused-scrollbar")));
        }))
        .is_err()
    };
    fn canvas() -> gpui::Canvas<()> {
        gpui::canvas(|_, _, _| (), |_, _, _, _| ())
    }
    let flowing: [(&Add, &str); 4] = [
        (&|cued| cued.child(div()), "a div in the flow"),
        (
            &|cued| cued.child(div().id("placed")),
            "an identified div in the flow",
        ),
        (&|cued| cued.child(canvas()), "a canvas in the flow"),
        (
            &|cued| cued.child(div().into_any_element()),
            "a div in the flow made an element",
        ),
    ];
    for (add, what) in flowing {
        assert!(refused(add), "a cued list refuses {what}");
    }
    let placed: [(&Add, &str); 5] = [
        (
            &|cued| cued.child(div().absolute().inset_0()),
            "an absolute div",
        ),
        (
            &|cued| cued.child(div().id("placed").absolute()),
            "an absolute identified div",
        ),
        (
            &|cued| cued.child(canvas().absolute().size_full()),
            "an absolute canvas",
        ),
        (
            &|cued| cued.children([div().absolute().into_any_element()]),
            "an absolute div made an element",
        ),
        (
            &|cued| cued.child("a text"),
            "a text, whose place it cannot read",
        ),
    ];
    for (add, what) in placed {
        assert!(!refused(add), "a cued list takes {what}");
    }
}

/// A cued list is the node its owner sizes, its divider drawn beside it
/// ([`ScrollCue::divider`]), with its cue drawn over it outside the
/// layout's flow: what the owner sets on the cued list lands on the list
/// that scrolls, so a list of two rows given 100 px less its divider
/// scrolls in all of them, and ends where the divider begins. The cue
/// paints after the rows and the divider and over the list alone, at
/// scales 1, 1.5 and 2: the bottom fade of a 40 px list, opaque at the
/// list's edge, and the track and thumb of a 100 px one lie over the
/// rows' fills and end where the divider begins; and the scrollbar takes
/// the pointer over its track, a press below its thumb scrolling the
/// rows, and none on the divider. The cue once lay in a flex column of
/// its own around the list, which took the owner's sizing and divider,
/// left the list as tall as its rows and measured the list's whole
/// subtree again in every frame: File History's header and footer cost
/// 70 to 94 µs a frame more in a release build. Laid on the list without
/// it, the divider took from the list's bounds, which the fades, the
/// track and its hitbox are laid over, and the track ran onto it.
#[gpui::test]
fn a_cued_list_is_the_node_its_owner_sizes(cx: &mut gpui_kit::TestAppContext) {
    init_app(cx);
    let scroll = ScrollHandle::new();
    let (list, cx) = cx.add_window_view(|_, _| Owned {
        scroll: scroll.clone(),
        height: px(100.),
        rows: 2,
    });
    // Where each frame painted the rows' fills, the cue's quads and the
    // divider, by their order and their mask.
    let painted = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .map(|quad| {
                    (
                        quad.order,
                        quad.background,
                        quad.border_color,
                        logical(quad.bounds, scale),
                        logical(quad.content_mask.bounds, scale),
                    )
                })
                .collect::<Vec<_>>()
        })
    };
    let row: gpui_kit::Background = Hsla::from(rgb(OWNED_ROW)).into();
    let divider = Hsla::from(rgb(OWNED_DIVIDER));
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.01);
    for scale in [1., 1.5, 2.] {
        cx.update(|window, _| window.set_scale_factor(scale));
        list.update(cx, |list, cx| {
            list.height = px(100.);
            list.rows = 2;
            cx.notify();
        });
        scroll.set_offset(point(px(0.), px(0.)));
        draw(cx);
        let edge = owned_divider_top(cx, px(100.));
        let region = cx.debug_bounds("owned-list").expect("the list");
        assert!(
            scroll.bounds() == region && near(region.bottom(), edge),
            "at scale {scale}, the list {region:?} scrolls in the 100 px its owner gave \
                 it less its divider, to {edge:?}"
        );
        for (height, cue) in [(40., "fade"), (100., "thumb")] {
            list.update(cx, |list, cx| {
                list.height = px(height);
                list.rows = 30;
                cx.notify();
            });
            scroll.set_offset(point(px(0.), px(0.)));
            draw(cx);
            let at = format!("at scale {scale}, a {height} px list's {cue}");
            let edge = owned_divider_top(cx, px(height));
            let region = cx.debug_bounds("owned-list").expect("the list");
            assert!(
                scroll.bounds() == region && near(region.bottom(), edge),
                "{at}: the list {region:?} is its owner's node and ends where its \
                     divider begins, {edge:?}"
            );
            let quads = painted(cx);
            let last_row = quads
                .iter()
                .filter(|quad| quad.1 == row)
                .map(|quad| quad.0)
                .max()
                .expect("rows painted");
            let line = quads
                .iter()
                .find(|quad| quad.2 == divider)
                .expect("the divider painted");
            assert!(
                near(line.3.top(), edge) && near(line.3.bottom(), px(height)),
                "{at}: the divider {:?} lies from {edge:?} to the owner's {height} px",
                line.3
            );
            let cues: Vec<_> = quads
                .iter()
                .filter(|quad| {
                    quad.1 != row
                        && quad.2 != divider
                        && !quad.1.is_transparent()
                        && quad.3.intersects(&region)
                        && quad.3.size.height < region.size.height
                        && quad.3.size.width < region.size.width + px(0.5)
                        && (cue == "fade") == (quad.3.size.width > px(20.))
                })
                .collect();
            assert!(!cues.is_empty(), "{at} is painted: {quads:?}");
            for quad in cues {
                assert!(
                    quad.0 > last_row && quad.0 > line.0,
                    "{at} {quad:?} paints over the rows and after the divider"
                );
                assert!(
                    quad.3.bottom() <= edge + px(0.01) && quad.4.bottom() <= edge + px(0.01),
                    "{at} {quad:?} ends where the divider of {region:?} begins, {edge:?}"
                );
            }
            if cue == "fade" {
                let (_, bottom) = painted_fades(cx, region);
                assert!(
                    bottom.is_some(),
                    "{at}: its fade is opaque at the list's edge, {edge:?}: {quads:?}"
                );
            }
        }
        let list = scroll.bounds();
        let track = Bounds::from_corners(
            point(list.right() - Scrollbar::width(), list.top()),
            list.bottom_right(),
        );
        let filled = cx.update(|window, _| {
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| !quad.background.is_transparent())
                .map(|quad| logical(quad.bounds, scale))
                .filter(|fill| {
                    (fill.left() - track.left()).abs() < px(0.5)
                        && (fill.right() - track.right()).abs() < px(0.5)
                        && fill.size.height > track.size.height / 2.
                })
                .map(|fill| fill.bottom())
                .fold(px(0.), Pixels::max)
        });
        assert!(
            near(filled, edge),
            "at scale {scale}, the track's fill ends at {filled:?}, where the divider \
                 begins, {edge:?}"
        );
        // A press on the divider below the track meets no scrollbar.
        let on_divider = point(track.center().x, (edge + px(100.)) / 2.);
        cx.simulate_mouse_move(on_divider, None, Modifiers::default());
        cx.simulate_mouse_down(on_divider, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(on_divider, MouseButton::Left, Modifiers::default());
        draw(cx);
        assert_eq!(
            scroll.offset().y,
            px(0.),
            "at scale {scale}, a press on the divider at {on_divider:?} scrolls nothing"
        );
        // The kit moves the rows under a dragged thumb at most once a
        // frame's time by the wall clock, which a test does not wait on;
        // a press on the track below the thumb meets the same hitbox,
        // and brings the rows there.
        let thumb = painted_thumb(cx, track).expect("a thumb");
        let below = point(thumb.center().x, track.bottom() - px(4.));
        assert!(
            below.y > thumb.bottom(),
            "the track runs on below {thumb:?}"
        );
        cx.simulate_mouse_move(below, None, Modifiers::default());
        cx.simulate_mouse_down(below, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(below, MouseButton::Left, Modifiers::default());
        draw(cx);
        assert!(
            scroll.offset().y < px(-20.),
            "at scale {scale}, a press on the track below the thumb scrolls the rows, \
                 to {:?}",
            scroll.offset()
        );
        cx.simulate_mouse_move(point(px(300.), px(300.)), None, Modifiers::default());
    }
}

/// A list its owner decided overflows keeps the gutter, so its rows
/// keep their width as decided, but draws its scrollbar only where its
/// rows overflow it too: a list of three rows, 60 px, in a 100 px view
/// decided to overflow draws no scrollbar, and with 20 rows draws one.
/// Decided alone, a list with nothing to scroll laid out a scrollbar's
/// track, as File History's header did at 14 pt in a 472 × 1,000
/// window.
#[gpui::test]
fn a_decided_cue_draws_no_scrollbar_over_rows_that_fit(cx: &mut gpui_kit::TestAppContext) {
    let (list, cx) = cued_window(cx, 100., Pixels::ZERO, 3);
    list.update(cx, |list, cx| {
        list.decided = Some(true);
        cx.notify();
    });
    draw(cx);
    assert!(
        cx.debug_bounds("cued-list/scrollbar").is_none(),
        "rows that fit draw no scrollbar"
    );
    let row = cx.debug_bounds("cued-row-0").expect("a row");
    assert!(
        row.size.width <= px(200.) - ScrollCue::gutter() + px(0.5),
        "the rows {row:?} keep the gutter decided"
    );
    list.update(cx, |list, cx| {
        list.rows = 20;
        cx.notify();
    });
    draw(cx);
    assert!(
        cx.debug_bounds("cued-list/scrollbar").is_some(),
        "rows that overflow draw it"
    );
}

/// The fades the first frame drawn after `input` paints over the list
/// A cued list's thumb, the only cue that more rows lie past its edge,
/// paints the palette's thumb in every palette, 2:1 or more against the
/// canvas and the panel. In `border` it stood 1.52:1 off Midnight's
/// canvas, 1.39:1 off its panel and 1.28:1 off Braden's canvas.
#[gpui::test]
fn a_cued_lists_thumb_reads_two_to_one_in_every_palette(cx: &mut gpui_kit::TestAppContext) {
    const ROOM: Pixels = px(8.);
    let (_list, cx) = cued_window(cx, 120., ROOM, 20);
    let bar = Scrollbar::width();
    let mut failures = Vec::new();
    for (name, palette) in appearance::test_palettes() {
        cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
        draw(cx);
        let bounds = cx.debug_bounds("cued-list").expect("the list");
        // The scrollbar's viewport, which its track fills.
        let track = Bounds::new(
            point(bounds.right() - ROOM - bar - px(4.), bounds.top() + ROOM),
            size(bar + px(4.), bounds.size.height - ROOM * 2.),
        );
        let thumb = palette.scrollbar_thumb();
        let painted = painted_thumb_fill(cx, track);
        if painted != Some(gpui_kit::Background::from(Hsla::from(rgb(thumb)))) {
            failures.push(format!("{name}: painted {painted:?}, not #{thumb:06x}"));
        }
        for (surface, color) in [("canvas", palette.canvas), ("panel", palette.panel)] {
            let ratio = contrast(thumb, color);
            if ratio < 2. {
                failures.push(format!(
                    "{name}: #{thumb:06x} {ratio:.3}:1 on the {surface}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// A list that keeps room around its rows is cued where a thumb moves,
/// which it judges by the track its scrollbar lies along, the list less
/// that room, which is where the kit lays it: 60 px tall with 8 px
/// around its rows, a 44 px track shorter than [`SHORTEST_SCROLL_TRACK`],
/// it draws no scrollbar, and 80 px tall, a 64 px track, it draws one.
/// Judged by the list's whole height, the 60 px list drew a thumb along a
/// track shorter than the thumb. Every [`ScrollCue`] follows the rule; it
/// was once a list's own choice. At either length its overflowing rows
/// keep the scrollbar's gutter, so they never move as it crosses.
#[gpui::test]
fn a_cue_judges_the_track_its_scrollbar_lies_along(cx: &mut gpui_kit::TestAppContext) {
    const ROOM: Pixels = px(8.);
    let (list, cx) = cued_window(cx, 60., ROOM, 20);
    let bar = Scrollbar::width();
    for (height, cued) in [(60., false), (80., true), (60., false)] {
        list.update(cx, |list, cx| {
            list.height = px(height);
            cx.notify();
        });
        draw(cx);
        let bounds = cx.debug_bounds("cued-list").expect("the list");
        let row = cx.debug_bounds("cued-row-0").expect("its first row");
        assert!(
            row.right() < bounds.right() - ROOM - px(0.5),
            "{height} px: the overflowing row {row:?} keeps a gutter in {bounds:?}"
        );
        // The scrollbar's viewport, which its track fills.
        let track = Bounds::new(
            point(bounds.right() - ROOM - bar - px(4.), bounds.top() + ROOM),
            size(bar + px(4.), bounds.size.height - ROOM * 2.),
        );
        let thumb = painted_thumb(cx, track);
        assert_eq!(
            thumb.is_some(),
            cued,
            "{height} px: a scrollbar ({thumb:?}) only along a track a thumb moves on"
        );
        assert_eq!(
            cx.debug_bounds("cued-list/scrollbar").is_some(),
            cued,
            "{height} px: the scrollbar's element is drawn only along a track a thumb moves on"
        );
        assert_eq!(
            painted_fades(cx, bounds).1.is_some(),
            !cued,
            "{height} px: a list at its top fades its bottom edge only where it draws no scrollbar"
        );
    }
}

/// A list too short for the kit's thumb to move along its track draws no
/// scrollbar and cues the rows beyond its edges with a fade at each edge
/// they continue past: at 13 and 18 pt, 40 px tall with ten 20 px rows,
/// it leaves no scrollbar element behind, its rows keep the gutter they
/// keep beside a scrollbar, so they never move as the list grows or
/// shrinks past the shortest track, and at its top it fades its bottom
/// edge alone, part way down both,
/// and scrolled to its end its top alone. Each fade is the scaled 8 px,
/// at most a quarter of the list, so it grows with the text, and lies
/// across the list's whole width. A side header's controls region at
/// its 36–44 px floor once drew the kit's 48 px thumb along a track
/// shorter than the thumb.
#[gpui::test]
fn a_list_too_short_for_a_thumb_fades_the_edges_its_rows_continue_past(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (list, cx) = cued_window(cx, 40., Pixels::ZERO, 10);
    let scroll = list.read_with(cx, |list, _| list.scroll.clone());
    let mut fades = Vec::new();
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        scroll_list_to(cx, &scroll, 0.);
        let at = format!("{text} pt");
        let region = cx.debug_bounds("cued-list").expect("the list");
        assert!(
            (region.size.height - px(40.)).abs() < px(0.01) && scroll.max_offset().y > px(100.),
            "{at}: the 40 px list {region:?} overflows"
        );
        let bar = Scrollbar::width() + px(4.);
        let track = Bounds::new(
            point(region.right() - bar, region.top()),
            size(bar, region.size.height),
        );
        assert!(
            cx.debug_bounds("cued-list/scrollbar").is_none() && painted_thumb(cx, track).is_none(),
            "{at}: the list {region:?} draws no scrollbar"
        );
        let row = cx.debug_bounds("cued-row-0").expect("its first row");
        let gutter = ScrollCue::gutter();
        assert!(
            (row.right() - (region.right() - gutter)).abs() < px(0.5),
            "{at}: the row {row:?} keeps the {gutter:?} gutter it keeps beside a scrollbar in {region:?}"
        );
        let fade = cx
            .update(|_, _| appearance::ui_size(8.))
            .min(region.size.height / 4.);
        let near = |painted: Option<Pixels>| {
            painted.is_some_and(|height| (height - fade).abs() < px(0.01))
        };
        let (top, bottom) = painted_fades(cx, region);
        assert!(
            top.is_none() && near(bottom),
            "{at}: at its top the list fades its bottom edge alone by {fade:?}, not {top:?} and {bottom:?}"
        );
        scroll_list_to(cx, &scroll, 0.5);
        let (top, bottom) = painted_fades(cx, region);
        assert!(
            near(top) && near(bottom),
            "{at}: part way down the list fades both edges, not {top:?} and {bottom:?}"
        );
        scroll_list_to(cx, &scroll, 1.);
        let (top, bottom) = painted_fades(cx, region);
        assert!(
            near(top) && bottom.is_none(),
            "{at}: scrolled to its end the list fades its top edge alone, not {top:?} and {bottom:?}"
        );
        fades.push(fade);
    }
    assert!(
        fades[1] > fades[0],
        "the fade grows with the text: {fades:?}"
    );
}

/// A list too short for a thumb leaves no scrollbar behind: 40 px tall
/// with ten rows that overflow it, it draws no scrollbar element, so no
/// hidden bar stands at its edge for a pointer or an assistive
/// technology to meet, and it still reports itself, as it does 80 px
/// tall with its scrollbar, as a scroll view that clips its rows, at
/// its own bounds.
#[gpui::test]
fn a_list_too_short_for_a_thumb_leaves_no_scrollbar_behind_and_reports_a_scroll_view(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (list, cx) = cued_window(cx, 80., Pixels::ZERO, 10);
    for (height, bar) in [(80., true), (40., false), (80., true)] {
        list.update(cx, |list, cx| {
            list.height = px(height);
            cx.notify();
        });
        draw(cx);
        written::forget();
        draw(cx);
        assert_eq!(
            cx.debug_bounds("cued-list/scrollbar").is_some(),
            bar,
            "{height} px: a scrollbar element only along a track a thumb moves on"
        );
        let region = cx.debug_bounds("cued-list").expect("the list");
        let written = written::get("cued-list").expect("the list writes its node");
        let (node, layout) = (written.node, written.layout.expect("laid out"));
        let scale = cx.update(|window, _| f64::from(window.scale_factor()));
        assert!(
            node.role() == gpui::accesskit::Role::ScrollView
                && node.clips_children()
                && (layout.y1 - layout.y0 - f64::from(f32::from(region.size.height)) * scale).abs()
                    < 0.5,
            "{height} px: the list {region:?} reports itself as a scroll view that clips its rows, not {node:?} at {layout:?}"
        );
    }
}

/// How far each fade reaches with the focused control's ring at each
/// place along a 100 px list whose fades are 10 px: a ring above the
/// list, wholly outside it, or below it leaves both fades whole, as one
/// in the list's middle, between the bands, does; a ring inside a band
/// ends that band where the ring begins, the other whole; and a ring
/// that reaches the list's edge, or past it, leaves that edge no fade.
/// A ring just outside an edge, touching it, is outside the list, so
/// the fade there stays whole. Without the checks that the ring lies
/// within the list, a ring above it took the top fade away, and one
/// below it the bottom's.
#[test]
fn a_fade_stops_short_of_a_ring_only_inside_its_band() {
    let list = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(100.)));
    let fade = px(10.);
    let ring = |top: f32, bottom: f32| {
        Some(Bounds::from_corners(
            point(px(10.), px(top)),
            point(px(150.), px(bottom)),
        ))
    };
    for (at, ring, reach) in [
        ("no ring", None, (fade, fade)),
        ("above the list", ring(-30., -20.), (fade, fade)),
        (
            "touching the top edge from outside",
            ring(-14., 0.),
            (fade, fade),
        ),
        ("reaching the top edge", ring(-2., 12.), (px(0.), fade)),
        ("inside the top band", ring(4., 20.), (px(4.), fade)),
        (
            "below the top band, above the bottom one",
            ring(40., 60.),
            (fade, fade),
        ),
        ("inside the bottom band", ring(80., 96.), (fade, px(4.))),
        ("reaching the bottom edge", ring(88., 102.), (fade, px(0.))),
        (
            "touching the bottom edge from outside",
            ring(100., 114.),
            (fade, fade),
        ),
        ("below the list", ring(120., 130.), (fade, fade)),
        ("across the whole list", ring(-5., 105.), (px(0.), px(0.))),
    ] {
        assert_eq!(fade_reach(list, fade, ring), reach, "a ring {at}: {ring:?}");
    }
}

/// A list's fades follow its length in the frame that changes it: rows
/// arriving in a 200 px list, whose track holds a thumb that moves, draw
/// no fade in the first frame that draws them, while its scrollbar is
/// still to come, and none once it has come; shrunk to 40 px, the list
/// fades its bottom edge in the frame that shrinks it, and that frame
/// draws no scrollbar: no scrollbar element, which a pointer would meet,
/// and nothing painted in its column. Decided by the overflow alone as
/// it painted, the tall list drew a bottom fade for a frame before its
/// scrollbar, on Tags, the branch chooser, the GitHub panel's body and
/// the Reflog's entries as they opened; and decided as the cue
/// rendered, the shrunk list's bar painted over the new fade for the
/// frame that shrank it, its hitbox live.
#[gpui::test]
fn a_list_s_fades_follow_its_length_in_the_frame_drawn(cx: &mut gpui_kit::TestAppContext) {
    let (list, cx) = cued_window(cx, 200., Pixels::ZERO, 1);
    let region = cx.debug_bounds("cued-list").expect("the list");
    let grown = list.clone();
    let first = first_frame_fades(cx, region, move |_, cx| {
        grown.update(cx, |list, cx| {
            list.rows = 30;
            cx.notify();
        })
    });
    assert_eq!(
        first,
        (None, None),
        "the first frame of a tall list's arriving rows fades no edge"
    );
    // Every frame the cue draws its scrollbar in, as the frame paints.
    let barred = |frames: &[in_frame::probe::Frame]| {
        frames
            .iter()
            .any(|frame| frame.region == "cued-list/scrollbar" && frame.part("scrollbar").is_some())
    };
    in_frame::probe::watch();
    draw(cx);
    assert!(
        cx.debug_bounds("cued-list/scrollbar").is_some()
            && barred(&in_frame::probe::take())
            && painted_fades(cx, region) == (None, None),
        "the tall list cues its rows with a scrollbar and no fade"
    );
    let short = Bounds::new(region.origin, size(region.size.width, px(40.)));
    // The scrollbar's column, where the kit paints its track and thumb.
    let column = Bounds::from_corners(
        point(short.right() - Scrollbar::width() - px(4.), short.top()),
        short.bottom_right(),
    );
    let shrunk = list;
    let ((top, bottom), painted) = cx.update(|window, cx| {
        shrunk.update(cx, |list, cx| {
            list.height = px(40.);
            cx.notify();
        });
        window.draw(cx).clear(cx);
        let scale = window.scale_factor();
        let painted: Vec<_> = window
            .painted_quads()
            .into_iter()
            .filter(|quad| !quad.background.is_transparent())
            .map(|quad| logical(quad.bounds, scale))
            .filter(|fill| {
                fill.left() >= column.left() - px(0.5)
                    && fill.right() <= column.right() + px(0.5)
                    && fill.intersects(&column)
            })
            .collect();
        (fades_in(window, cx, short), painted)
    });
    let frames = in_frame::probe::take();
    in_frame::probe::stop();
    assert!(
        !barred(&frames) && painted.is_empty(),
        "the frame that shrinks the list to 40 px draws no scrollbar: {painted:?} painted in \
             its column {column:?}, {frames:?}"
    );
    assert!(
        top.is_none() && bottom.is_some(),
        "the frame that shrinks the list to 40 px fades its bottom edge, not {top:?} and {bottom:?}"
    );
}

/// A short list's fades follow what it shows in the frame that shows it,
/// and catch no pointer. Rows that arrive in a list that fit fade its
/// bottom edge in the first frame that draws them: decided as the cue
/// rendered, from the reach the list kept from the frame before, they
/// drew none, and nothing drew the list again. A wheel over the bottom
/// fade scrolls the rows beneath it, and the frame it draws fades both
/// edges; one to the end leaves the top's alone, and one back to the top
/// the bottom's alone, each in that one frame.
#[gpui::test]
fn a_short_list_s_fades_follow_its_rows_and_a_wheel_in_the_frame_drawn(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (list, cx) = cued_window(cx, 40., Pixels::ZERO, 1);
    let region = cx.debug_bounds("cued-list").expect("the list");
    assert_eq!(
        painted_fades(cx, region),
        (None, None),
        "a list whose rows fit fades no edge"
    );
    let grown = list;
    let (top, bottom) = first_frame_fades(cx, region, move |_, cx| {
        grown.update(cx, |list, cx| {
            list.rows = 10;
            cx.notify();
        })
    });
    assert!(
        top.is_none() && bottom.is_some(),
        "the frame that draws the rows that arrived fades the bottom edge alone, not {top:?} and {bottom:?}"
    );
    let wheel = |by: f32, cx: &mut VisualTestContext| {
        first_frame_fades(cx, region, move |window, cx| {
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    // Over the bottom fade.
                    position: point(region.center().x, region.bottom() - px(2.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(by))),
                    modifiers: Modifiers::default(),
                    touch_phase: TouchPhase::Moved,
                    source: Default::default(),
                }),
                cx,
            );
        })
    };
    let first = cx.debug_bounds("cued-row-0").expect("the first row");
    let (top, bottom) = wheel(-15., cx);
    let moved = cx.debug_bounds("cued-row-0").expect("the first row");
    assert!(
        (first.top() - moved.top() - px(15.)).abs() < px(0.5),
        "a wheel over the bottom fade scrolls the rows beneath it: {first:?} to {moved:?}"
    );
    assert!(
        top.is_some() && bottom.is_some(),
        "the frame the wheel draws fades both edges, not {top:?} and {bottom:?}"
    );
    let (top, bottom) = wheel(-10_000., cx);
    let last = cx.debug_bounds("cued-row-9").expect("the last row");
    assert!(
        (last.bottom() - region.bottom()).abs() < px(0.5),
        "the wheel scrolls to the rows' end {last:?} in {region:?}"
    );
    assert!(
        top.is_some() && bottom.is_none(),
        "the frame the wheel to the end draws fades the top edge alone, not {top:?} and {bottom:?}"
    );
    let (top, bottom) = wheel(10_000., cx);
    assert!(
        top.is_none() && bottom.is_some(),
        "the frame the wheel back draws fades the bottom edge alone, not {top:?} and {bottom:?}"
    );
}

/// Tags' 30 rows overflow its list at 1000 × 680, and its scrollbar's
/// thumb follows the list's offset in a gutter clear of every ring.
#[gpui::test]
async fn tags_list_cues_rows_beyond_its_edge(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (_host, root, _browser, list, cx) = open_tags_list(cx, fixture.path(), 30);
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let rows = selectors("tag-row", 30);
    assert_scroll_cue(cx, &root, list.scroll(), "tags-list", room, &rows);
}

/// Tags' three rows fit its list: it paints no thumb, and its rows keep
/// their width.
#[gpui::test]
async fn tags_list_that_fits_paints_no_thumb(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (_host, root, _browser, _list, cx) = open_tags_list(cx, fixture.path(), 3);
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    assert_no_scroll_cue(cx, &root, "tags-list", room, &selectors("tag-row", 3));
}

/// Ten Push to… buttons overflow the tag inspector's list at
/// 1000 × 680, and its scrollbar's thumb follows the list's offset in a
/// gutter clear of every ring.
#[gpui::test]
async fn push_list_cues_buttons_beyond_its_edge(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (_host, root, list, cx) = open_push_list(cx, fixture.path(), 10);
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let pushes = selectors("push-tag-remote", 10);
    assert_scroll_cue(cx, &root, list.scroll(), "tag-remote-list", room, &pushes);
}

/// Two Push to… buttons fit the tag inspector's list: it paints no
/// thumb, and the buttons keep their width.
#[gpui::test]
async fn push_list_that_fits_paints_no_thumb(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (_host, root, _list, cx) = open_push_list(cx, fixture.path(), 2);
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    assert_no_scroll_cue(
        cx,
        &root,
        "tag-remote-list",
        room,
        &selectors("push-tag-remote", 2),
    );
}
