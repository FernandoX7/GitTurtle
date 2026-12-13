use super::super::*;
use super::helpers::*;
use core::prelude::v1::test;

/// The panel's body takes the height its content needs up to the room the dialog's height
/// cap leaves it ([`appearance::dialog_max_height`], less the dialog's own chrome), so the
/// connection pane's help reads whole at 18 pt in a 461 × 490 window: with the content
/// running past the body, the dialog's foot reaches that cap and stays inside it, the help
/// shows whole once the body scrolls to it, and Tab onto Connect below it reveals Connect
/// whole. The body was the window less a fixed 220 px
/// scaled with the text, 185 px there where the cap leaves 265 px, and native QA saw the
/// help taller than the body (QA-97). At 13 pt the same holds in that window, and in a
/// 1,480 × 973 window the content fits: the body holds it unscrolled, the help whole, as
/// before.
#[gpui::test]
async fn the_body_takes_the_room_the_dialog_cap_leaves_and_shows_the_connection_help_whole(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = repository_window(cx);
    // Tab's bindings, the installed focus ring and motion at rest.
    crate::focus_ring::sweep::prepare(&app, cx);
    let panel = cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        let panel = cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx));
        panel.update(cx, |panel, cx| panel.close(window, cx));
        panel
    });
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    for (interface, width, height) in [(18, 461., 490.), (13, 461., 490.), (13, 1480., 973.)] {
        let at = format!("{interface} pt in {width} × {height}");
        cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        open_panel(&app, cx).await;
        if !panel.read_with(cx, |panel, _| panel.review.connection_open) {
            crate::copy_feedback::tests::click(cx, "github-account-options");
            cx.run_until_parked();
        }
        scroll.set_offset(point(px(0.), px(0.)));
        draw(cx);
        draw(cx);
        let body = cx.debug_bounds("github-panel").expect("the body");
        let (dialog, foot) = dialog_frame(cx);
        let cap = cx.update(|window, _| appearance::dialog_max_height(window));
        assert!(
            dialog.bottom() <= foot + px(0.5),
            "{at}: the dialog ends at {:?}, below its cap's foot {foot:?} ({cap:?} tall)",
            dialog.bottom()
        );
        let help = cx
            .debug_bounds("github-connection-help")
            .expect("the connection pane's help");
        let inside = |line: Bounds<Pixels>, body: Bounds<Pixels>| {
            line.top() >= body.top() - px(0.5) && line.bottom() <= body.bottom() + px(0.5)
        };
        if width > 1000. {
            assert_eq!(
                scroll.max_offset().y,
                px(0.),
                "{at}: the content fits the body"
            );
            assert!(
                inside(help, body),
                "{at}: the help {help:?} shows whole in the body {body:?}"
            );
            cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
            settle_panel(&app, cx).await;
            continue;
        }
        // The content runs past the body, which takes all the room the cap leaves it.
        assert!(
            scroll.max_offset().y > px(0.),
            "{at}: the content runs past the body"
        );
        assert!(
            dialog.bottom() >= foot - px(1.),
            "{at}: the body, {:?} tall, stops short of the room the dialog's cap leaves it: \
             the dialog ends at {:?}, its cap's foot at {foot:?}",
            body.size.height,
            dialog.bottom()
        );
        // Scrolled to the help, the body shows it whole.
        let offset =
            (scroll.offset().y + (body.top() - help.top())).clamp(-scroll.max_offset().y, px(0.));
        scroll.set_offset(point(px(0.), offset));
        draw(cx);
        draw(cx);
        let help = cx.debug_bounds("github-connection-help").unwrap();
        assert!(
            inside(help, body),
            "{at}: scrolled to the help, the body {body:?} shows it {help:?} whole"
        );
        // Tab onto Connect, from the body's top, reveals it whole.
        scroll.set_offset(point(px(0.), px(0.)));
        draw(cx);
        let mut stops = 0;
        while !ringed(cx, "github-connect") {
            stops += 1;
            assert!(stops <= 12, "{at}: Tab reaches Connect");
            cx.simulate_keystrokes("tab");
            for _ in 0..3 {
                crate::width_walk::frame(cx);
            }
        }
        let connect = cx.debug_bounds("github-connect").unwrap();
        assert!(
            inside(connect, body),
            "{at}: Tab shows Connect {connect:?} whole in the body {body:?}"
        );
        cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
        settle_panel(&app, cx).await;
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A list inside the body clips its rows to its own viewport, so the lines of the rows
/// it has scrolled out of itself are no lines of the body, which its reveals stop clear of:
/// only lines a person can see count. The previous attempts' list, at the content's end
/// and scrolled to its own top, its later rows below its foot, here runs past the body's
/// bottom edge, where the list's clip and the body's coincide, and the body once kept the
/// hidden rows' lines all the same (FU15-D's review): phantom lines that could leave a
/// reveal no place to stop, so it stayed where it cut a line the person sees.
#[gpui::test]
async fn lines_a_list_in_the_body_hides_are_no_lines_of_the_body(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = repository_window(cx);
    let panel = cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        let panel = cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx));
        panel.update(cx, |panel, cx| panel.close(window, cx));
        panel
    });
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    open_panel(&app, cx).await;
    panel.update(cx, |panel, cx| {
        panel.attempts = (0..10)
            .map(|index| drafts::Attempt {
                destination: format!("GitHub fixture attempt {index}"),
                outcome: "Previous outbound result".into(),
                completed_reply_sha256: None,
            })
            .collect();
        panel.review.recovery_open = true;
        cx.notify();
    });
    draw(cx);
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    // The list's top 40 px above the body's foot, the rest of it below.
    let body = cx.debug_bounds("github-panel").expect("the body");
    let list = cx.debug_bounds("github-attempt-list").expect("the list");
    let offset = scroll.offset().y + (body.bottom() - px(40.) - list.top());
    scroll.set_offset(point(px(0.), offset));
    draw(cx);
    draw(cx);
    let body = cx.debug_bounds("github-panel").unwrap();
    let list = cx.debug_bounds("github-attempt-list").unwrap();
    assert!(
        list.top() < body.bottom() && list.bottom() > body.bottom(),
        "the list {list:?} runs past the body's foot {body:?}"
    );
    let last = cx
        .debug_bounds("github-attempt-9")
        .expect("the last attempt, drawn");
    assert!(
        last.top() > list.bottom(),
        "the list {list:?} hides its last row {last:?} below its foot"
    );
    let lines = panel.read_with(cx, |panel, cx| panel.review.body_blocks.lines(cx));
    let hidden: Vec<_> = lines
        .iter()
        .filter(|(top, bottom)| *bottom > list.bottom() + px(0.5) && *top < last.bottom())
        .collect();
    assert_eq!(
        hidden,
        Vec::<&(Pixels, Pixels)>::new(),
        "no line below the list's foot {list:?} is the body's"
    );
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
}

/// The conversation list clips its conversations to its own viewport as the attempts'
/// list does: scrolled to its top on a PR's Overview at 13 pt in a 461 × 490 window and
/// running past the body's foot, the lines of its conversations it hides below its own
/// foot are no lines of the body, where they once counted (FU15-D's review).
#[gpui::test]
async fn conversations_the_list_hides_are_no_lines_of_the_body(cx: &mut TestAppContext) {
    let (_fixture, _app, panel, pull, cx) = fixture_panel(cx).await;
    let (body_scroll, list_scroll) = cx.read(|cx| {
        let panel = panel.read(cx);
        (
            panel.review.body_scroll.clone(),
            panel.conversations.list_scroll.clone(),
        )
    });
    show_overview(&panel, &pull, (13, 461., 490.), cx);
    let frames = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
    };
    // The list's top 40 px above the body's foot, the rest of it below.
    list_scroll.set_offset(point(px(0.), px(0.)));
    let body = cx.debug_bounds("github-panel").expect("the body");
    let list = cx.debug_bounds("github-threads").expect("the list");
    let offset = (body_scroll.offset().y + (body.bottom() - px(40.) - list.top()))
        .clamp(-body_scroll.max_offset().y, px(0.));
    body_scroll.set_offset(point(px(0.), offset));
    frames(cx);
    let body = cx.debug_bounds("github-panel").unwrap();
    let list = cx.debug_bounds("github-threads").unwrap();
    assert!(
        list.top() < body.bottom() && list.bottom() > body.bottom(),
        "the list {list:?} runs past the body's foot {body:?}"
    );
    // Where each text the list hides below its own foot starts, read from the
    // accessibility nodes a fresh frame writes.
    use crate::native_accessibility::written;
    written::forget();
    crate::tags::tests::draw(cx);
    let scale = cx.update(|window, _| window.scale_factor());
    let mut hidden = Vec::new();
    for id in written::inside("github-threads") {
        let Some(text) = written::get(&id) else {
            continue;
        };
        let (Role::Label, Some(layout)) = (text.node.role(), text.layout) else {
            continue;
        };
        // A text's box can stand a little taller than the lines it paints, so only its
        // first line's top is certain: where the text is wholly below the list's foot.
        let top = px(layout.y0 as f32 / scale);
        if top >= list.bottom() - px(0.5) {
            hidden.push(top);
        }
    }
    assert!(
        !hidden.is_empty(),
        "the list {list:?} hides text below its foot"
    );
    let lines = panel.read_with(cx, |panel, cx| panel.review.body_blocks.lines(cx));
    let kept: Vec<_> = lines
        .iter()
        .filter(|(top, _)| {
            hidden
                .iter()
                .any(|hidden| (*top - *hidden).abs() < px(0.01))
        })
        .collect();
    assert_eq!(
        kept,
        Vec::<&(Pixels, Pixels)>::new(),
        "no line the list hides below its foot {list:?} is the body's"
    );
}

/// Tab onto Connect, enabled in a panel that is no offline fixture and runs no request,
/// as opening it over a repository leaves it (it reads local settings and drafts only),
/// shows Connect whole and leaves no line cut at the body's edges at 18 pt and at 13 pt
/// in a 461 × 490 window: each line of the body's text and each of its one-line controls
/// lies wholly inside the body or wholly outside it, where the reveal stopped a little
/// short or went a little further. Tab on onto Copy sign-in command and Disconnect, and
/// Shift+Tab back up onto Account options, do the same, unless no place the body can
/// scroll to clears every line with the control whole ([`assert_reveal_rule`]). Revealed
/// as one part, the connection pane, taller than the body at 18 pt, showed its foot and
/// left the help's second line cut at the body's top edge (FU14-E's review).
#[gpui::test]
async fn a_reveal_leaves_no_line_cut_at_the_body_edges(cx: &mut TestAppContext) {
    walk_connection_reveals(cx, &[18, 13], [461.]).await;
}

/// The reveals of [`a_reveal_leaves_no_line_cut_at_the_body_edges`] keep their rule
/// wherever the connection pane's text wraps, at 18, 17 and 13 pt (the largest interface
/// size is 18) in windows from 430 px to 500 px wide, 490 px tall, as each platform's text
/// measures it, every 5 px: on Linux the walk's stops change at 430, 439, 454, 468 and 497
/// px at 18 pt, 430, 435, 448 and 475 px at 17 pt and 478 px at 13 pt, and each width
/// costs a quarter of a second. From 468 px at 18 pt the help takes five lines, as macOS
/// lays it out at 461 px, and no block start kept the control whole with both edges
/// clear: Tab onto Connect left Copy sign-in command cut at the body's foot, and Tab onto
/// Copy left Disconnect cut there, 336..375 in the body 93..358, as on macOS (hosted run
/// 42032620931), where the top edge at the foot of the help's first line clears both.
/// Shift+Tab back onto Account options there, with the toolbar's controls each on a row
/// of their own above the pane, has nowhere clear to stop.
fn collect_help_wrap_transitions(
    lo: i32,
    h_lo: i32,
    hi: i32,
    h_hi: i32,
    measure: &mut impl FnMut(i32) -> i32,
    out: &mut Vec<i32>,
) {
    if h_lo == h_hi {
        return;
    }
    if hi - lo <= 1 {
        out.push(hi);
        return;
    }
    let mid = lo + (hi - lo) / 2;
    let h_mid = measure(mid);
    collect_help_wrap_transitions(lo, h_lo, mid, h_mid, measure, out);
    collect_help_wrap_transitions(mid, h_mid, hi, h_hi, measure, out);
}

#[gpui::test]
async fn reveals_keep_their_rule_wherever_the_connection_help_wraps(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let sizes = [18u8, 17, 13];
    let mut plan: Vec<(u8, Vec<f32>)> = Vec::with_capacity(sizes.len());
    {
        let (_fixture, app, cx) = repository_window(cx);
        crate::focus_ring::sweep::prepare(&app, cx);
        let panel = cx.update(|window, cx| {
            let repo = app.read(cx).repository.clone().unwrap();
            let panel = cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx));
            panel.update(cx, |panel, cx| panel.close(window, cx));
            panel
        });
        cx.simulate_resize(size(px(430.), px(490.)));
        draw(cx);
        open_panel(&app, cx).await;
        if !panel.read_with(cx, |panel, _| panel.review.connection_open) {
            crate::copy_feedback::tests::click(cx, "github-account-options");
            cx.run_until_parked();
        }
        for interface in sizes {
            cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
            let mut measure = |width: i32| -> i32 {
                cx.simulate_resize(size(px(width as f32), px(490.)));
                settled_frame(cx, &[], 2);
                let help = cx
                    .debug_bounds("github-connection-help")
                    .expect("the connection help");
                (f32::from(help.size.height) * 2.).round() as i32
            };
            let h_lo = measure(430);
            let h_hi = measure(500);
            let mut transitions = Vec::new();
            collect_help_wrap_transitions(430, h_lo, 500, h_hi, &mut measure, &mut transitions);
            let mut widths = vec![430i32];
            for t in transitions {
                widths.push((t - 1).max(430));
                widths.push(t);
            }
            widths.push(500);
            widths.sort_unstable();
            widths.dedup();
            plan.push((interface, widths.into_iter().map(|w| w as f32).collect()));
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
        cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
        settle_panel(&app, cx).await;
        cx.update(|window, _| window.remove_window());
        cx.executor().run_until_parked();
    }
    walk_connection_reveals_plan(cx, plan).await;
}

/// At 17 pt in a 440 × 490 window, as Linux wraps the connection help in six lines,
/// Shift+Tab from Connect back onto Account options leaves no line cut at the body's
/// edges: no block start keeps Account options whole with both edges clear, and the body
/// stops with its bottom edge at the foot of the help's fifth line, 365, its top edge at
/// 94, between Refresh and New pull request. It once stopped at 91.5, Refresh's foot, and
/// left that line cut by 2.5 px at the body's foot (FU16-B's review): the body counted
/// the help's lines 25 px apart, GPUI's line height rounded to a whole point, where the
/// text draws them 25.5 px apart, its line height snapped to a device pixel, and it took
/// no place where its bottom edge lies at a line's foot. macOS measures the help in
/// another font, where the swept test holds the rule.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn shift_tab_onto_account_options_at_17_pt_leaves_the_help_whole(cx: &mut TestAppContext) {
    let walked = walk_connection_reveals(cx, &[17], [440.]).await;
    let step = walked
        .iter()
        .find(|step| step.step == ("shift-tab", "github-account-options"))
        .expect("the walk takes Shift+Tab onto Account options");
    assert_eq!(
        step.cut,
        Vec::<String>::new(),
        "{}: Shift+Tab onto Account options leaves no line cut at the body's edges",
        step.at
    );
}

/// Tab and Shift+Tab through the connection pane show each line of its help whole at some
/// stop, at 17 pt in a 440 × 490 window and at 18 pt in a 480 × 490 one, as Linux wraps the
/// help in six and five lines: each reveal moves the body the least that shows the control
/// whole with no line cut at its edges ([`review::clear_of_lines`]). Safe stops first, Tab
/// onto Connect at 17 pt took the body to Connect's row, 386.5 px down, past the help's
/// second to sixth lines, which no stop of the walk then showed whole, and at 18 pt in 480
/// px the help's first line was never whole (FU18-D's review).
#[gpui::test]
async fn the_connection_walk_shows_every_help_line_whole(cx: &mut TestAppContext) {
    let walked = walk_connection_reveals(cx, &[17, 18], [440., 480.]).await;
    assert_every_help_line_whole(&walked);
}

/// With a repository path of about 120 characters ([`long_path_window`]), at 13, 17 and 18
/// pt in a 440 × 490 window, the connection pane's "Local worktree:" line keeps to one
/// line, the path elided in its middle keeping its top directory and its last component
/// ("Local worktree: /tmp/…/compact" where that fits beside the label), measured as laid
/// out and fitting the line, so the line's own elision cuts nothing more, with the whole
/// path its accessible name and its tooltip; and each line of the help is whole at some
/// stop of the pane's Tab walk. The line wrapped with the path: six lines at 17 pt, and
/// then no stop of the walk showed the help's first line whole (FU26-A's review).
#[gpui::test]
async fn a_long_worktree_path_keeps_to_one_line_and_leaves_the_help_whole(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    // A GPUI test's seeds share the thread and the tooltips noted on it.
    crate::views::CONTROL_TOOLTIPS.with(|tooltips| tooltips.borrow_mut().clear());
    let mut checked = 0;
    let check = |cx: &mut VisualTestContext, at: &str, path: &std::path::Path| {
        let whole = path.display().to_string();
        assert!(
            whole.len() >= 110,
            "{at}: the fixture's path is long: {whole}"
        );
        let top = format!("/{}", whole[1..].split('/').next().unwrap());
        let line = cx
            .debug_bounds("github-worktree")
            .expect("the worktree line");
        let height = label_line(cx);
        assert!(
            line.size.height <= height + px(0.5),
            "{at}: the worktree line is one line, {height:?} tall: {line:?}"
        );
        let shown = PATH_LINE_SHOWN
            .with_borrow(Clone::clone)
            .expect("the worktree line is drawn");
        let path = shown
            .strip_prefix("Local worktree: ")
            .unwrap_or_else(|| panic!("{at}: {shown:?} starts with its label"));
        let measure = |cx: &mut VisualTestContext, text: &str| {
            cx.update(|window, _| {
                crate::views::laid_out_text_width(
                    crate::views::shaped_width(
                        text,
                        appearance::ui_text(12.),
                        FontWeight::NORMAL,
                        window,
                    ),
                    window,
                )
            })
        };
        let drawn = measure(cx, &shown);
        assert!(
            drawn <= line.size.width - px(1.) + px(0.01),
            "{at}: {shown:?}, {drawn:?} wide, fits its line, {line:?}"
        );
        let kept = format!("{top}/…/compact");
        let fits = measure(cx, &format!("Local worktree: {kept}")) <= line.size.width - px(1.);
        assert!(
            path != whole
                && path.ends_with("/compact")
                && if fits {
                    path.starts_with(&format!("{top}/…/"))
                } else {
                    top.starts_with(path.trim_end_matches("…/compact"))
                },
            "{at}: {path:?} keeps {top} and compact, as {kept:?} where it fits"
        );
        let named = written::get("github-worktree")
            .map(|line| line.node)
            .and_then(|node| node.label().or(node.value()).map(str::to_owned));
        assert_eq!(
            named,
            Some(format!("Local worktree: {whole}")),
            "{at}: the line's accessible name holds the whole path"
        );
        let tooltip = crate::views::CONTROL_TOOLTIPS
            .with(|tooltips| tooltips.borrow().get("github-worktree").cloned());
        assert_eq!(
            tooltip,
            Some(format!("Local worktree: {whole}")),
            "{at}: the line's tooltip holds the whole path"
        );
        checked += 1;
    };
    let walked =
        walk_connection_reveals_with(cx, long_path_window, &[13, 17, 18], [440.], check).await;
    assert_eq!(checked, 3, "the line is checked at each size");
    assert_every_help_line_whole(&walked);
}

/// A window drawing one [`PathLine`] of a long path, `width` wide, in `family` where one
/// is given and in the window's font otherwise.
struct PathLineView {
    width: Pixels,
    family: Option<SharedString>,
}

impl Render for PathLineView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(self.width)
            .text_size(px(12.))
            .when_some(self.family.clone(), |line, family| line.font_family(family))
            .child(PathLine {
                prefix: "Local worktree: ",
                path: "/home/someone/projects/a-repository-path-long-enough-to-elide/compact"
                    .into(),
                size: px(12.),
            })
    }
}

/// A window drawing a [`PathLine`] ([`PathLineView`]), 300 px wide in its own font.
fn path_line_window(cx: &mut TestAppContext) -> (Entity<PathLineView>, &mut VisualTestContext) {
    crate::views::tests::init_app(cx);
    cx.add_window_view(|_, _| PathLineView {
        width: px(300.),
        family: None,
    })
}

/// Draws `view` `width` wide in `family`, and returns how many times a path line's text
/// has been worked out.
fn draw_path_line(
    view: &Entity<PathLineView>,
    width: f32,
    family: Option<&'static str>,
    cx: &mut VisualTestContext,
) -> usize {
    view.update(cx, |view, cx| {
        view.width = px(width);
        view.family = family.map(Into::into);
        cx.notify();
    });
    cx.run_until_parked();
    PATH_LINE_MEASURED.with(std::cell::Cell::get)
}

/// A [`PathLine`] drawn in another font works its text out again in that font, as the
/// header's identity does ([`crate::views::LineKey`]), and a frame at rest works out
/// nothing. Keyed on its size, scale, width and path alone, it kept the text it had
/// measured in the font before.
#[gpui::test]
async fn a_path_line_in_another_font_is_measured_in_it(cx: &mut TestAppContext) {
    // A GPUI test's seeds share the thread and its caches.
    PATH_LINES.with_borrow_mut(|kept| *kept = crate::views::Measured::new());
    let (view, cx) = path_line_window(cx);
    let before = draw_path_line(&view, 300., None, cx);
    assert_eq!(
        draw_path_line(&view, 300., None, cx),
        before,
        "a frame at rest works out nothing"
    );
    assert_eq!(
        draw_path_line(&view, 300., Some("Desktop Mono"), cx),
        before + 1,
        "a line in another font is worked out in it"
    );
}

/// [`PathLine`]s drawn at two widths in turn, as two windows with the GitHub panel drawn
/// at different widths are, work their text out once for each width and keep both
/// ([`crate::views::Measured`]). A cache of one slot worked each line out again on the
/// other's frames, every frame.
#[gpui::test]
async fn path_lines_at_two_widths_drawn_in_turn_are_measured_once_each(cx: &mut TestAppContext) {
    // A GPUI test's seeds share the thread and its caches.
    PATH_LINES.with_borrow_mut(|kept| *kept = crate::views::Measured::new());
    let before = PATH_LINE_MEASURED.with(std::cell::Cell::get);
    let (view, cx) = path_line_window(cx);
    for _ in 0..3 {
        for width in [300., 360.] {
            draw_path_line(&view, width, None, cx);
        }
    }
    assert_eq!(
        PATH_LINE_MEASURED.with(std::cell::Cell::get) - before,
        2,
        "each width is worked out once"
    );
}

/// The connection pane's "Local worktree:" line builds its text once for the panel's
/// repository, with the panel ([`PathText`]): frames that draw the open pane at rest build
/// none of it. Each frame built the path's text, the line's label and their shared
/// strings again.
#[gpui::test]
async fn frames_at_rest_build_none_of_the_worktree_lines_text(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = long_path_window(cx);
    crate::focus_ring::sweep::prepare(&app, cx);
    open_panel(&app, cx).await;
    crate::copy_feedback::tests::click(cx, "github-account-options");
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("github-worktree").is_some(),
        "the open pane draws the worktree line"
    );
    PATH_TEXT_BUILT.with(|built| built.set(0));
    draw(cx);
    draw(cx);
    assert_eq!(
        PATH_TEXT_BUILT.with(std::cell::Cell::get),
        0,
        "frames at rest build none of the line's text"
    );
}

/// Fails unless each line of the connection help is whole at some stop of `walked`'s walk
/// at each place it was taken ([`walk_connection_reveals`]).
fn assert_every_help_line_whole(walked: &[Walked]) {
    let mut places: Vec<&str> = walked.iter().map(|step| step.at.as_str()).collect();
    places.dedup();
    for at in places {
        let steps: Vec<&Walked> = walked.iter().filter(|step| step.at == at).collect();
        let lines = steps.iter().map(|step| step.help).max().unwrap_or(0);
        assert!(lines > 1, "{at}: the help takes lines: {lines}");
        let missing: Vec<usize> = (1..=lines)
            .filter(|line| {
                let name = format!("github-connection-help line {line}");
                !steps.iter().any(|step| step.whole.contains(&name))
            })
            .collect();
        assert_eq!(
            missing,
            Vec::<usize>::new(),
            "{at}: each line of the help is whole at some stop of the walk"
        );
    }
}

async fn walk_connection_reveals_plan(
    cx: &mut TestAppContext,
    plan: Vec<(u8, Vec<f32>)>,
) -> Vec<Walked> {
    walk_connection_reveals_cases(cx, repository_window, &plan, |_, _, _| {}).await
}

/// Each PR row is one text column: the title, a Button's label, and the
/// context line below the Button start at the Button's label inset and
/// end at the same edge, whatever the title's length, and each keeps one
/// line, cut with an ellipsis, in a wide and a narrow window.
#[gpui::test]
async fn pull_request_rows_share_one_text_column(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = repository_window(cx);
    let repo = cx.read(|cx| app.read(cx).repository.clone().unwrap());
    let panel = cx.update(|window, cx| {
        cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx))
    });
    app.read_with(cx, |app, _| app.operations.drain());
    cx.run_until_parked();
    let short = github::review::fixture_pull(false);
    let mut long = short.clone();
    long.number = 43;
    long.title = "Keep every captured review position through a repository change ".repeat(6);
    long.head.branch = format!("feature/{}", "a-long-topic-branch-name-".repeat(6));
    long.user.login = "a-reviewer-with-a-long-account-name".into();
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.rows = vec![short, long];
            panel.close(window, cx);
        });
        app.update(cx, |app, cx| app.open_github(window, cx));
    });
    settle_panel(&app, cx).await;
    let inset = appearance::ui_size(crate::LABEL_INSET);
    for width in [1480., 640.] {
        cx.simulate_resize(size(px(width), px(980.)));
        draw(cx);
        let lines = |cx: &mut VisualTestContext, number: u64| {
            let mut bounds = |selector: String| {
                cx.debug_bounds(selector.clone().leak())
                    .unwrap_or_else(|| panic!("{selector} at {width} px"))
            };
            (
                bounds(format!("github-pr-{number}")),
                bounds(format!("github-pr-title-{number}")),
                bounds(format!("github-pr-context-{number}")),
            )
        };
        let (_, short_title, short_context) = lines(cx, 42);
        for number in [42, 43] {
            let (button, title, context) = lines(cx, number);
            let at = format!("#{number} at {width} px: title {title:?}, context {context:?}");
            assert!(
                (title.left() - (button.left() + inset)).abs() < px(0.01),
                "{at}"
            );
            assert!((title.left() - context.left()).abs() < px(0.01), "{at}");
            assert!((title.right() - context.right()).abs() < px(0.01), "{at}");
            assert!(context.right() <= button.right() - inset + px(0.01), "{at}");
            assert_eq!(title.size.height, short_title.size.height, "{at}: one line");
            assert_eq!(
                context.size.height, short_context.size.height,
                "{at}: one line"
            );
        }
    }
    cx.update(|window, cx| window.close_dialog(cx));
}

/// PR rows are list rows, as the Files list's are: unselected, a row rests on the panel
/// surface and lifts to the hover surface under both its lines; the selected row rests on
/// the selected surface and lifts to the selected row's hover. A press on the title or the
/// row's foot darkens the whole row to the selected surface, as list rows do. The title
/// Button draws no fill of its own in any of these, so the row lifts and darkens once.
/// The whole lit row opens the PR as the title does, at 18 pt even 6 px in from its edge
/// in the row's foot. In Midnight and Daylight. Unselected rows once drew nothing at rest,
/// the pointer lifted the title's line alone, and a press darkened that line alone.
#[gpui::test]
async fn pull_request_rows_rest_and_lift_as_list_rows(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = repository_window(cx);
    // The dialog opens at rest, so the pointer lands where the rows were measured: its
    // open animation moved them 10 to 13 px after they were read, which left the pointer
    // above #43 in some runs.
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let panel = cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        let panel = cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx));
        panel.update(cx, |panel, cx| {
            panel.review.fixture = true;
            panel.account = Some("offline-reviewer".into());
            panel.destination.update(cx, |input, cx| {
                input.set_value("gitturtle-fixture/native-review", window, cx)
            });
            let short = github::review::fixture_pull(false);
            let mut other = short.clone();
            other.number = 43;
            panel.rows = vec![short, other];
            panel.close(window, cx);
        });
        app.update(cx, |app, cx| app.open_github(window, cx));
        panel
    });
    settle_panel(&app, cx).await;
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    let fill = |color: u32| gpui_kit::Background::from(gpui_kit::Hsla::from(rgb(color)));
    let painted = |cx: &mut VisualTestContext, selector: String| {
        let bounds = cx
            .debug_bounds(selector.clone().leak())
            .unwrap_or_else(|| panic!("{selector} is drawn"));
        appearance::painted_row(cx, bounds).0
    };
    let hover = |cx: &mut VisualTestContext, selector: &str| {
        let bounds = cx.debug_bounds(selector.to_owned().leak()).unwrap();
        cx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
        draw(cx);
    };
    // In a dark and a light palette, each pass from no PR open.
    for theme in [
        appearance::ThemeChoice::Midnight,
        appearance::ThemeChoice::Daylight,
    ] {
        cx.update(|_, cx| theme.apply(None, cx));
        let p = cx.update(|_, cx| palette(cx));
        panel.update(cx, |panel, _| panel.pull = None);
        cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
        draw(cx);
        for number in [42, 43] {
            let card = painted(cx, format!("github-pr-card-{number}"));
            assert_eq!(card, [fill(p.panel)], "#{number} rests on the panel");
            assert!(
                painted(cx, format!("github-pr-{number}")).is_empty(),
                "#{number}'s title"
            );
        }
        for line in ["github-pr-43", "github-pr-context-43"] {
            hover(cx, line);
            let card = painted(cx, "github-pr-card-43".into());
            assert_eq!(card, [fill(p.row_hover(false))], "{line} lifts the row");
            assert!(
                painted(cx, "github-pr-43".into()).is_empty(),
                "{line}: the row lifts once"
            );
            let other = painted(cx, "github-pr-card-42".into());
            assert_eq!(other, [fill(p.panel)], "{line} leaves #42 at rest");
        }

        // A press on the title darkens the whole row, the title drawing nothing of its own;
        // released off the row, on a control it did not press, it opens nothing.
        let title = cx.debug_bounds("github-pr-43").unwrap();
        cx.simulate_mouse_down(title.center(), MouseButton::Left, Modifiers::default());
        draw(cx);
        let pressed = (
            painted(cx, "github-pr-card-43".into()),
            painted(cx, "github-pr-43".into()),
        );
        assert_eq!(
            pressed,
            (vec![fill(p.selected)], vec![]),
            "a press on #43's title"
        );
        let away = cx.debug_bounds("github-pr-42").unwrap().center();
        cx.simulate_mouse_move(away, Some(MouseButton::Left), Modifiers::default());
        cx.simulate_mouse_up(away, MouseButton::Left, Modifiers::default());
        draw(cx);

        // The whole lit row opens the PR: 6 px in from its left edge, in its foot below the
        // context line, where the line's margin and the row's own padding took no click.
        // Pressed there, the whole row darkens.
        let row = cx.debug_bounds("github-pr-card-42").unwrap();
        let foot = point(row.left() + px(6.), row.bottom() - px(2.));
        cx.simulate_mouse_move(foot, None, Modifiers::default());
        cx.simulate_mouse_down(foot, MouseButton::Left, Modifiers::default());
        draw(cx);
        let pressed = (
            painted(cx, "github-pr-card-42".into()),
            painted(cx, "github-pr-42".into()),
        );
        assert_eq!(
            pressed,
            (vec![fill(p.selected)], vec![]),
            "a press at {foot:?}"
        );
        cx.simulate_mouse_up(foot, MouseButton::Left, Modifiers::default());
        settle_panel(&app, cx).await;
        draw(cx);
        assert_eq!(
            panel.read_with(cx, |panel, _| panel.pull.as_ref().map(|pull| pull.number)),
            Some(42),
            "a click at {foot:?} in {row:?} opens its PR"
        );
        // The open PR's "Pull requests" shows the list above it, #42 selected.
        crate::copy_feedback::tests::click(cx, "github-back-list");
        draw(cx);
        let lifted = fill(p.row_hover(true));
        for line in ["github-pr-context-42", "github-pr-42"] {
            hover(cx, line);
            assert_eq!(painted(cx, "github-pr-card-42".into()), [lifted], "{line}");
            assert!(
                painted(cx, "github-pr-42".into()).is_empty(),
                "{line}: the row lifts once"
            );
        }
        hover(cx, "github-pr-context-43");
        assert_eq!(painted(cx, "github-pr-card-42".into()), [fill(p.selected)]);
        assert!(painted(cx, "github-pr-42".into()).is_empty(), "{theme:?}");
    }
    cx.update(|window, cx| {
        window.close_dialog(cx);
        appearance::apply_text_sizes(13, 12, window, cx);
    });
}

/// In a 1480 × 980 window, as the native review shows the panel, at 13
/// and 18 pt, Tab reaches the controls along the panel's sides and each
/// draws its focus ring whole inside every clip around it (the focus
/// sweep, `focus_ring::sweep`): the PR list's full-width rows, whose rings
/// the list cut at its own edges, Recover drafts at the left and Comment
/// on selection at the right, with the body's scrollbar gutter and
/// without it, and Source's editor, whose box rings its edge as Changes'
/// does: the editor draws no edge, and Tab onto it showed no ring.
#[gpui::test]
async fn the_panel_keeps_its_edge_controls_rings_inside_its_clips(cx: &mut TestAppContext) {
    use crate::focus_ring::sweep;
    let (_fixture, app, cx) = repository_window(cx);
    sweep::prepare(&app, cx);
    let repo = cx.read(|cx| app.read(cx).repository.clone().unwrap());
    let panel = cx.update(|window, cx| {
        cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx))
    });
    app.read_with(cx, |app, _| app.operations.drain());
    cx.run_until_parked();
    let pull = github::review::fixture_pull(false);
    let mut other = pull.clone();
    other.number = 43;
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.rows = vec![pull.clone(), other];
            panel.review.fixture = true;
            panel.close(window, cx);
        });
        app.update(cx, |app, cx| app.open_github(window, cx));
    });
    settle_panel(&app, cx).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    let scroll = cx.read(|cx| panel.read(cx).review.body_scroll.clone());
    let mut failures = Vec::new();
    let mut gutters = Vec::new();
    for interface in sweep::SIZES {
        sweep::interface_size(cx, interface);
        for (view, controls) in [
            (
                "list",
                &["github-pr-42", "github-pr-43", "github-recovery-toggle"][..],
            ),
            (
                "Files",
                &["github-inline-start", "github-recovery-toggle"][..],
            ),
            ("Source", &["github-inline-start"][..]),
        ] {
            cx.update(|window, cx| {
                panel.update(cx, |panel, cx| {
                    if view != "list" {
                        panel.pull = Some(pull.clone());
                        panel.review.files = files.clone();
                        panel.review.section = Section::Files;
                        panel.review.show_list = false;
                        panel.select_review_file(0, window, cx);
                        panel.review_source(usize::from(view == "Source"), window, cx);
                    } else {
                        panel.pull = None;
                        panel.review.show_list = true;
                    }
                    panel.focus_visible_section(window, cx);
                    cx.notify();
                })
            });
            settle_panel(&app, cx).await;
            let surface = format!("the GitHub panel's {view}");
            let rings = sweep::walk(&app, cx, &surface, interface, &mut failures);
            gutters.push(scroll.max_offset().y > px(0.));
            // Each control's ring, as the walk saw it, lies outside its edge.
            for &control in controls {
                let bounds = cx
                    .debug_bounds(control)
                    .unwrap_or_else(|| panic!("{control} in {surface} at {interface} pt"));
                let ringed = rings.iter().any(|ring| {
                    ring.size.width - bounds.size.width >= px(5.99)
                        && ring.size.height - bounds.size.height >= px(5.99)
                        && (ring.center().x - bounds.center().x).abs() < px(0.5)
                });
                assert!(
                    ringed,
                    "Tab rings {control} in {surface} at {interface} pt: {bounds:?} among \
                     {rings:?}"
                );
            }
            // Source's editor draws no edge of its own; its box rings its edge, over the
            // text, inside its border, wherever the body had scrolled it then.
            if view == "Source" {
                let source = cx
                    .debug_bounds("github-source-patch")
                    .expect("Source's box");
                let inside = source.dilate(px(-1.));
                assert!(
                    rings.iter().any(|ring| {
                        [
                            (ring.left(), inside.left()),
                            (ring.right(), inside.right()),
                            (ring.size.height, inside.size.height),
                        ]
                        .into_iter()
                        .all(|(drawn, edge)| (drawn - edge).abs() <= px(0.5))
                    }),
                    "Tab rings Source's box {source:?} at {interface} pt: {rings:?}"
                );
            }
        }
    }
    sweep::assert_whole(failures);
    assert!(
        gutters.contains(&true) && gutters.contains(&false),
        "the body overflows in some views and fits in others: {gutters:?}"
    );
}

/// The panel's text starts at one edge in a 1480 × 980 window at 13 and
/// 18 pt: the dialog's title, the fixture banner, a notice and each PR
/// row's two lines start where the pager's and Recover drafts' Buttons,
/// at the panel's edge, start their labels. They started at four: the
/// title at the edge, the banner 6.5 px in, the Buttons' labels 10 px and
/// the PR rows' text 20.75 px, inside their cards. In a PR's Files, the
/// file-page bound below the files' pager starts there too, a phrase to a
/// line inside the file list's column; it started at the edge. The column
/// beside the file list starts its own text one inset in from its edge,
/// where the Changes button starts its label: the prompt before a file is
/// chosen, then the file's path and the range hint, with the patch box at
/// the edge. The path and hint started at the edge, the prompt 16 px in.
/// The draft status beside the section tabs ends one inset in from the
/// panel's right edge, where the Buttons there end their labels.
#[gpui::test]
async fn the_panel_starts_its_text_at_one_edge(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = repository_window(cx);
    let repo = cx.read(|cx| app.read(cx).repository.clone().unwrap());
    let panel = cx.update(|window, cx| {
        cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx))
    });
    app.read_with(cx, |app, _| app.operations.drain());
    cx.run_until_parked();
    let pull = github::review::fixture_pull(false);
    let mut other = pull.clone();
    other.number = 43;
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.rows = vec![pull, other];
            panel.review.fixture = true;
            panel.notice = Some("Fixture PRs refreshed.".into());
            panel.close(window, cx);
        });
        app.update(cx, |app, cx| app.open_github(window, cx));
    });
    settle_panel(&app, cx).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    for interface in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
        draw(cx);
        let at = |cx: &mut VisualTestContext, selector: &'static str| {
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} at {interface} pt"))
        };
        let edge = at(cx, "github-panel-content").left();
        let text = edge + text_inset();
        let starts = [
            ("title", at(cx, "github-title").left()),
            ("banner", at(cx, "github-fixture-mode").left()),
            ("notice", at(cx, "github-notice").left()),
            ("PR title", at(cx, "github-pr-title-42").left()),
            ("PR context", at(cx, "github-pr-context-42").left()),
            // A Button at the edge starts its label the inset in.
            ("pager", at(cx, "github-previous").left() + text_inset()),
            (
                "drafts",
                at(cx, "github-recovery-toggle").left() + text_inset(),
            ),
        ];
        // Within the device pixel layout puts an edge on: at 18 pt the inset is 13.85 px.
        for (name, start) in starts {
            assert!(
                (start - text).abs() < px(0.5),
                "{interface} pt: {name} starts at {start:?}, not {text:?}: {starts:?}"
            );
        }
    }
    // The first PR's Files section, before a file is chosen and then with its first file in
    // Changes.
    let pull = github::review::fixture_pull(false);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    cx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.pull = Some(pull);
            panel.review.files = files;
            panel.review.section = Section::Files;
            panel.review.show_list = false;
            panel.save_status = "Draft saved locally".into();
            cx.notify();
        })
    });
    settle_panel(&app, cx).await;
    for (chosen, interface) in [(false, 13), (false, 18), (true, 13), (true, 18)] {
        if chosen && interface == 13 {
            cx.update(|window, cx| {
                panel.update(cx, |panel, cx| panel.select_review_file(0, window, cx))
            });
            settle_panel(&app, cx).await;
        }
        cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
        draw(cx);
        let at = |cx: &mut VisualTestContext, selector: &'static str| {
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} at {interface} pt in Files"))
        };
        // The column beside the file list starts its text where the mode buttons at its
        // edge start their labels, and its boxes at that edge.
        let column = at(cx, "github-file-column").left();
        let starts = if chosen {
            vec![
                ("path", at(cx, "github-file-title").left()),
                (
                    "Changes",
                    at(cx, "github-file-mode-0").left() + text_inset(),
                ),
                ("range hint", at(cx, "github-range-hint").left()),
                ("patch box", at(cx, "github-patch").left() + text_inset()),
            ]
        } else {
            vec![("choose a file", at(cx, "github-choose-file").left())]
        };
        for (name, start) in &starts {
            assert!(
                (*start - (column + text_inset())).abs() < px(0.5),
                "{interface} pt, Files' column at {column:?}: {name} starts at {start:?}: \
                 {starts:?}"
            );
        }
        // The draft status ends where the Buttons at the panel's right edge end their
        // labels.
        let end = at(cx, "github-panel-content").right() - text_inset();
        let saved = at(cx, "github-local-save").right();
        assert!(
            (saved - end).abs() < px(0.5),
            "{interface} pt: the draft status ends at {saved:?}, not {end:?}"
        );
        let text = at(cx, "github-panel-content").left() + text_inset();
        let list = at(cx, "github-file-focus");
        let bound = at(cx, "github-file-bound");
        let starts = [
            ("title", at(cx, "github-title").left()),
            (
                "pager",
                at(cx, "github-files-previous").left() + text_inset(),
            ),
            ("file bound", bound.left()),
        ];
        for (name, start) in starts {
            assert!(
                (start - text).abs() < px(0.5),
                "{interface} pt, Files: {name} starts at {start:?}, not {text:?}: {starts:?}"
            );
        }
        // Below the file list, across the panel, the bound is one line as tall as the
        // page number's, with its separator: in the list's column it took two.
        let line = at(cx, "github-files-page").size.height;
        assert!(
            bound.top() >= list.bottom() && (bound.size.height - line).abs() < px(0.01),
            "{interface} pt: the file bound {bound:?} is not one line {line:?} below the \
             file list {list:?}"
        );
        let (first, last) = (at(cx, "github-file-bound-0"), at(cx, "github-file-bound-1"));
        assert!(
            first.top() == last.top() && first.left() == bound.left(),
            "{interface} pt: the bound's phrases {first:?} and {last:?} share no line"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    cx.update(|window, cx| window.close_dialog(cx));
}

/// The local draft status ends a PR's section tabs' last line, centred on it, one line
/// that ends at the panel's label inset whatever its length, elided in its middle where
/// the tabs leave less room than it needs, its whole text its accessible name: it never
/// takes a line of its own, so the tabs and the conversation below them stay where they
/// were as it appears, changes or clears. At 13 and 18 pt in a 1480 × 980, a 1000 × 700
/// and a 461 × 490 window, with no status, "Saving local draft…", as Reply says, "Draft
/// saved locally", the failed save's status and the unsaved draft's longer one: at 461 px
/// "Saving local draft…" once took a line below the tabs and moved the rows under them
/// 39 px.
#[gpui::test]
async fn the_draft_status_stays_on_the_tabs_line(cx: &mut TestAppContext) {
    use crate::tags::tests::{draw, hovered_tooltips};
    // Every text run the window draws is marked (`width_walk::text_mark`).
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    let mark = gpui_kit::Background::from(crate::width_walk::text_mark());
    // Where the status's text is drawn inside its box `shown`.
    let drawn_text = |cx: &mut VisualTestContext, shown: Bounds<Pixels>| {
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let logical = |value: gpui_kit::ScaledPixels| px(value.0 / scale);
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == mark)
                .map(|quad| {
                    Bounds::new(
                        point(logical(quad.bounds.origin.x), logical(quad.bounds.origin.y)),
                        size(
                            logical(quad.bounds.size.width),
                            logical(quad.bounds.size.height),
                        ),
                    )
                })
                // The runs on its line, not a taller one overlapping it.
                .filter(|run| {
                    shown.contains(&run.center())
                        && run.top() >= shown.top() - px(0.5)
                        && run.bottom() <= shown.bottom() + px(0.5)
                })
                .reduce(|a, b| a.union(&b))
        })
    };
    cx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.pull = Some(pull);
            panel.review.section = Section::Overview;
            panel.review.show_list = false;
            cx.notify();
        })
    });
    settle_panel(&app, cx).await;
    let saving = "Saving local draft…";
    let saved = "Draft saved locally";
    let failed = "Draft save failed — keep this window open or copy the text";
    let unsaved = DraftIssue::Selection.save_message();
    // Whether some layout elided a status, hovered one it elided in view, and named one.
    let mut elided = false;
    let mut tipped = false;
    #[cfg_attr(not(target_os = "linux"), expect(unused_mut))]
    let mut named_elided = cfg!(not(target_os = "linux"));
    for (interface, width, height) in [
        (13, 1480., 980.),
        (18, 1480., 980.),
        (13, 1000., 700.),
        (18, 1000., 700.),
        (13, 461., 490.),
        (18, 461., 490.),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        let mut placed = None;
        for status in ["", saving, saved, failed, unsaved, ""] {
            cx.update(|_, cx| {
                panel.update(cx, |panel, cx| {
                    panel.save_status = status.into();
                    cx.notify();
                })
            });
            draw(cx);
            let at = format!("{interface} pt in {width} × {height}, {status:?}");
            let bounds = |cx: &mut VisualTestContext, selector: &'static str| {
                cx.debug_bounds(selector)
                    .unwrap_or_else(|| panic!("{at}: {selector}"))
            };
            let edge = bounds(cx, "github-panel-content");
            let row = ["github-section-0", "github-section-1", "github-section-2"]
                .map(|selector| bounds(cx, selector));
            let below = bounds(cx, "github-captured-identities");
            // The tabs and the conversation stay where no status leaves them in the
            // panel, which the dialog places.
            let drawn = (
                row.map(|tab| tab.origin - edge.origin),
                below.origin - edge.origin,
            );
            assert_eq!(
                *placed.get_or_insert(drawn),
                drawn,
                "{at}: the tabs or the rows below them moved"
            );
            if status.is_empty() {
                continue;
            }
            let shown = bounds(cx, "github-local-save");
            let (line, whole) = cx.update(|window, _| {
                let size = appearance::ui_text(12.);
                (
                    window
                        .text_style()
                        .line_height
                        .to_pixels(size.into(), window.rem_size()),
                    crate::views::shaped_width(
                        status,
                        size,
                        window.text_style().font_weight,
                        window,
                    ),
                )
            });
            // On the last tab's line, centred on it, one line ending where the Buttons at
            // the panel's right edge end their labels, and elided where it is narrower
            // than its text.
            let slack = px(0.5);
            let end = edge.right() - text_inset();
            let last = row[2];
            assert!(
                shown.left() >= last.right()
                    && (shown.right() - end).abs() < slack
                    && shown.size.height <= line + slack
                    && (shown.center().y - last.center().y).abs() < slack,
                "{at}: {shown:?} ({whole:?} as one line) beside {last:?}, ending at {end:?}"
            );
            let cut = shown.size.width + slack < whole;
            elided |= cut;
            // The drawn text itself ends there, a whole status's text as wide as it is, an
            // elided one's inside the box and narrower; the box ends in the ellipsis's
            // pixel of slack (`views::ellipsis_middle`) after the text's width rounded up
            // to a whole pixel, so a whole text ends at most 2 px before the inset.
            let body = bounds(cx, "github-panel");
            let shows = shown.bottom() <= body.bottom();
            let text = drawn_text(cx, shown);
            assert_eq!(
                text.is_some(),
                shows,
                "{at}: the status draws its text in {shown:?} where the body {body:?} shows it"
            );
            if let Some(text) = text {
                assert!(
                    if cut {
                        text.left() >= shown.left() - slack
                            && text.right() <= end + slack
                            && text.size.width < whole
                    } else {
                        text.right() <= end
                            && end - text.right() <= px(2.) + slack
                            && (text.size.width - whole).abs() <= px(1.)
                    },
                    "{at}: the status's text {text:?} ({whole:?} whole) ends at {end:?} in its \
                 box {shown:?}"
                );
            }
            // Hovering an elided status in view shows its whole text in its tooltip.
            if cut && !tipped && shows {
                review::SAVE_STATUS_TOOLTIP.with(|shown| shown.borrow_mut().take());
                assert_eq!(
                    hovered_tooltips(cx, "github-local-save"),
                    1,
                    "{at}: hovering the elided status shows a tooltip"
                );
                assert_eq!(
                    review::SAVE_STATUS_TOOLTIP
                        .with(|shown| shown.borrow_mut().take())
                        .as_deref(),
                    Some(status),
                    "{at}: the tooltip shows the status's whole text"
                );
                tipped = true;
            }
            // Where the body shows it, an assistive technology reaches its whole text.
            #[cfg(target_os = "linux")]
            if shows {
                use crate::native_accessibility::atspi_state_tests::{next_frame, reached};
                assert!(
                    reached(next_frame(cx))
                        .iter()
                        .any(|found| found.name == status),
                    "{at}: the status's whole text is its accessible name"
                );
                named_elided |= cut;
            }
        }
    }
    assert!(
        elided && tipped && named_elided,
        "a narrow window elides a long status, its tooltip and its name whole in view"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    cx.update(|window, cx| window.close_dialog(cx));
}

/// A draft status the section tabs' last line leaves less room than its insets and an
/// ellipsis starts a line of its own below the tabs, drawn there, rather than drawing
/// nothing beside them: at 18 pt with the long counts "Files · 300+", across window
/// widths from 400 to 520 px, some width leaves the tabs' last line too little, and at
/// every width the status is at least that wide, and the rows below the tabs stand where
/// they stood with no status, so saving moves nothing. The status took whatever room the
/// line left, down to none.
#[gpui::test]
async fn a_draft_status_with_too_little_room_starts_a_line_below_the_tabs(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    cx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.pull = Some(pull);
            panel.review.section = Section::Overview;
            panel.review.show_list = false;
            if let Some(file) = panel.review.files.first().cloned() {
                panel.review.files = vec![file; 300];
            }
            panel.review.files_next = true;
            panel.save_status = "Draft saved locally".into();
            cx.notify();
        })
    });
    settle_panel(&app, cx).await;
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    let least = text_inset() * 2. + appearance::ui_text(12.);
    let slack = px(0.5);
    let mut below = false;
    let rows = |cx: &mut VisualTestContext| {
        let edge = cx
            .debug_bounds("github-panel-content")
            .expect("the content");
        let row = cx
            .debug_bounds("github-captured-identities")
            .expect("the identities");
        row.origin - edge.origin
    };
    let is_below = |cx: &mut VisualTestContext, width: i32| -> bool {
        cx.simulate_resize(size(px(width as f32), px(490.)));
        settled_frame(cx, &[], 2);
        let last = cx.debug_bounds("github-section-2").expect("the Review tab");
        let status = cx
            .debug_bounds("github-local-save")
            .unwrap_or_else(|| panic!("18 pt in {width} × 490: the status is drawn"));
        status.top() >= last.bottom() - slack
    };
    let b0 = is_below(cx, 400);
    let b1 = is_below(cx, 520);
    let mut candidate_widths: Vec<i32> = Vec::new();
    if b0 != b1 {
        let mut lo = 0i32;
        let mut hi = 60i32;
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if is_below(cx, 400 + 2 * mid) == b0 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let t = 400 + 2 * hi;
        candidate_widths.extend([400, (t - 2).max(400), t, (t + 2).min(520), 520]);
    } else {
        let mut transitions = Vec::new();
        let mut prev_w = 400;
        let mut prev_b = b0;
        for w in (420..=520).step_by(20) {
            let b = is_below(cx, w);
            if b != prev_b {
                let mut lo = (prev_w - 400) / 2;
                let mut hi = (w - 400) / 2;
                while lo + 1 < hi {
                    let mid = (lo + hi) / 2;
                    if is_below(cx, 400 + 2 * mid) == prev_b {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                transitions.push(400 + 2 * hi);
                prev_b = b;
            }
            prev_w = w;
        }
        if !transitions.is_empty() {
            candidate_widths.push(400);
            for t in transitions {
                candidate_widths.extend([(t - 2).max(400), t, (t + 2).min(520)]);
            }
            candidate_widths.push(520);
        } else if b0 {
            candidate_widths.extend([400, 440, 480, 520]);
        } else {
            candidate_widths.extend((400..=520).step_by(2));
        }
    }
    candidate_widths.sort_unstable();
    candidate_widths.dedup();
    for width in candidate_widths {
        cx.simulate_resize(size(px(width as f32), px(490.)));
        let at = format!("18 pt in {width} × 490");
        // No status, then the saved draft's, which moves nothing below the tabs.
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.save_status = SharedString::default();
                cx.notify();
            })
        });
        draw(cx);
        let unsaid = rows(cx);
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.save_status = "Draft saved locally".into();
                cx.notify();
            })
        });
        draw(cx);
        assert_eq!(
            rows(cx),
            unsaid,
            "{at}: saving moved the rows below the tabs"
        );
        let tab = cx.debug_bounds("github-section-1").expect("the Files tab");
        let last = cx.debug_bounds("github-section-2").expect("the Review tab");
        assert!(
            tab.size.width > px(0.),
            "{at}: the Files tab reads its long count"
        );
        let status = cx
            .debug_bounds("github-local-save")
            .unwrap_or_else(|| panic!("{at}: the status is drawn"));
        assert!(
            status.size.width + text_inset() * 2. >= least - slack,
            "{at}: the status {status:?} keeps at least its insets and an ellipsis"
        );
        below |= status.top() >= last.bottom() - slack;
    }
    assert!(
        below,
        "some width leaves the tabs' last line too little, and the status starts its own"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    cx.update(|window, cx| window.close_dialog(cx));
}

/// Closing the panel while a reply stands its top line above the body, and opening it
/// again with no reply open, moves nothing in the body as it opens: the closed panel
/// forgets the line it pinned ([`Panel::close`]), so the reopened panel's first frame
/// does not take the line among its content for one leaving above the body and scroll
/// the body by the difference.
#[gpui::test]
async fn reopening_after_a_reply_moves_nothing_for_its_line(cx: &mut TestAppContext) {
    use crate::views::tests::draw;
    let long = format!("{MOVED} {MOVED} {MOVED} {MOVED}");
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    let pull = local_pull(&app, cx);
    let identity = github::review::fixture_pull(false)
        .capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let page = Client(UiTransport::Fixture { moved: false })
        .review_threads(&identity, None, &OperationControl::default())
        .unwrap();
    let target = page.items[0].target.clone();
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        panel.update(cx, |panel, _| {
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Overview;
            panel.receive_threads(page, None);
            panel.conversations.active = Some(target.clone());
            panel.notice = Some(long.clone());
        })
    });
    open_notice_panel(&app, &panel, (13, 461., 490.), cx).await;
    assert!(
        cx.debug_bounds("github-top-line").is_some(),
        "the line stands above the body beside the open reply"
    );
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    let offset = cx.update(|window, cx| {
        panel.update(cx, |panel, _| panel.conversations.active = None);
        app.update(cx, |app, cx| app.open_github(window, cx));
        let offset = point(px(0.), -px(40.));
        scroll.set_offset(offset);
        offset
    });
    draw(cx);
    assert!(
        cx.debug_bounds("github-top-line").is_none(),
        "the line stands among the content"
    );
    assert!(scroll.max_offset().y > px(40.), "the body scrolls");
    assert_eq!(
        scroll.offset(),
        offset,
        "the reopened panel's first frame moves the body for no line"
    );
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.notice = None;
            panel.close(window, cx);
        })
    });
}

/// Focus on a control the person scrolled out of view stays out of view as a reply
/// closes and its top line moves back among the content: the body's reveal finds the
/// viewport it recorded, moved by the body's own change (`shift_body`), and shows no focus
/// anew. Moved by the scroll's shift instead, the recorded viewport was a body of another
/// height, and the closing reply scrolled the body back to the destination field.
#[gpui::test]
async fn closing_a_reply_keeps_a_focused_control_where_it_was_scrolled(cx: &mut TestAppContext) {
    use crate::views::tests::draw;
    let long = format!("{MOVED} {MOVED} {MOVED} {MOVED}");
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    let pull = local_pull(&app, cx);
    let identity = github::review::fixture_pull(false)
        .capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let page = Client(UiTransport::Fixture { moved: false })
        .review_threads(&identity, None, &OperationControl::default())
        .unwrap();
    let target = page.items[0].target.clone();
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        panel.update(cx, |panel, _| {
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Overview;
            panel.receive_threads(page, None);
            panel.conversations.active = Some(target.clone());
            panel.notice = Some(long.clone());
        })
    });
    open_notice_panel(&app, &panel, (13, 461., 490.), cx).await;
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    // Focus on the destination field, shown, then the body scrolled to its end, the field
    // above it.
    cx.update(|window, cx| {
        let focus = panel.read(cx).destination.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    });
    draw(cx);
    draw(cx);
    scroll.set_offset(point(px(0.), -scroll.max_offset().y));
    draw(cx);
    draw(cx);
    let body = cx.debug_bounds("github-panel").expect("the body");
    let field = cx.debug_bounds("github-destination").expect("the field");
    assert!(
        field.bottom() <= body.top(),
        "the field {field:?} lies above the body {body:?}"
    );
    assert!(cx.debug_bounds("github-top-line").is_some());
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.conversations.active = None;
            cx.notify();
        });
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    draw(cx);
    draw(cx);
    assert!(
        cx.debug_bounds("github-top-line").is_none(),
        "the line moved back among the content"
    );
    let body = cx.debug_bounds("github-panel").expect("the body");
    let field = cx.debug_bounds("github-destination").expect("the field");
    assert!(
        field.bottom() <= body.top(),
        "the field {field:?} stays above the body {body:?} where it was scrolled"
    );
    cx.update(|window, cx| {
        assert!(
            panel
                .read(cx)
                .destination
                .read(cx)
                .focus_handle(cx)
                .is_focused(window),
            "focus stays on the field"
        );
        panel.update(cx, |panel, cx| {
            panel.notice = None;
            panel.close(window, cx);
        })
    });
}

/// Review's draft status gives way to Review submission…: where it fits beside the
/// button whole it stays on its line, from
/// the panel's text inset; where it does not, it takes a line of its own below the
/// button, wrapping inside the panel's text column, and the button keeps the panel's
/// right edge. At 18 pt in a 1280 × 800 window the unsaved draft's status pushed the
/// button past the panel's right edge, where Tab focused it with nothing drawn. At 13
/// and 18 pt in a 1480 × 980 and a 1000 × 700 window, with "Draft saved locally", the
/// failed save's status and the unsaved draft's longer one.
#[gpui::test]
async fn the_draft_status_gives_way_to_review_submission(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = repository_window(cx);
    let repo = cx.read(|cx| app.read(cx).repository.clone().unwrap());
    let panel = cx.update(|window, cx| {
        cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx))
    });
    app.read_with(cx, |app, _| app.operations.drain());
    cx.run_until_parked();
    let pull = github::review::fixture_pull(false);
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.rows = vec![pull.clone()];
            panel.review.fixture = true;
            panel.close(window, cx);
        });
        app.update(cx, |app, cx| app.open_github(window, cx));
    });
    settle_panel(&app, cx).await;
    cx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.pull = Some(pull);
            panel.review.section = Section::Review;
            panel.review.show_list = false;
            cx.notify();
        })
    });
    settle_panel(&app, cx).await;
    let saved = "Draft saved locally";
    let failed = "Draft save failed — keep this window open or copy the text";
    let unsaved = DraftIssue::Selection.save_message();
    let mut wrapped = false;
    for (interface, width, height) in [
        (13, 1480., 980.),
        (18, 1480., 980.),
        (13, 1000., 700.),
        (18, 1000., 700.),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        for status in [saved, failed, unsaved] {
            cx.update(|_, cx| {
                panel.update(cx, |panel, cx| {
                    panel.save_status = status.into();
                    cx.notify();
                })
            });
            draw(cx);
            let at = format!("{interface} pt in {width} × {height}, {status:?}");
            let bounds = |cx: &mut VisualTestContext, selector: &'static str| {
                cx.debug_bounds(selector)
                    .unwrap_or_else(|| panic!("{at}: {selector}"))
            };
            let edge = bounds(cx, "github-panel-content");
            let submit = bounds(cx, "github-review-submit");
            let shown = bounds(cx, "github-draft-status");
            let (line, whole) = cx.update(|window, _| {
                let size = appearance::ui_text(12.);
                (
                    window
                        .text_style()
                        .line_height
                        .to_pixels(size.into(), window.rem_size()),
                    crate::views::shaped_width(
                        status,
                        size,
                        window.text_style().font_weight,
                        window,
                    ),
                )
            });
            let slack = px(0.5);
            let (start, end) = (edge.left() + text_inset(), edge.right() - text_inset());
            // The button keeps the panel's right edge.
            assert!(
                (submit.right() - edge.right()).abs() < slack,
                "{at}: Review submission… {submit:?} ends at the panel's edge {edge:?}"
            );
            assert!(
                (shown.left() - start).abs() < slack && shown.right() <= end + slack,
                "{at}: the status {shown:?} lies from {start:?} to at most {end:?}"
            );
            let lines = (shown.size.height / line).round();
            if shown.top() < submit.bottom() {
                // Beside the button, whole on one line centred on it.
                assert!(
                    shown.right() <= submit.left()
                        && lines == 1.
                        && shown.size.width + slack >= whole
                        && (shown.center().y - submit.center().y).abs() < slack,
                    "{at}: {shown:?} ({whole:?} on one line) beside {submit:?}"
                );
            } else {
                // Below it, its lines holding the whole text.
                wrapped = true;
                assert!(
                    status != saved
                        && (shown.size.height - line * lines).abs() < slack
                        && shown.size.width * lines + slack >= whole,
                    "{at}: {shown:?} ({whole:?}) below {submit:?} in {lines} lines of \
                     {line:?}"
                );
            }
        }
    }
    assert!(wrapped, "a long status takes a line of its own somewhere");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    cx.update(|window, cx| window.close_dialog(cx));
}

/// A PR's Overview keeps its rows inside the panel at 13 and 18 pt in a 461 and a
/// 1,480 px window, below the body's fold too, where the width walk sees nothing drawn
/// (`width_walk`): a row that cannot hold its label beside its Button wraps the label
/// below it, at the panel's text inset. The PR title beside Pull requests, the PR
/// pager's page and the drafts policy beside Recover drafts ran past a narrow panel on
/// one line, as the Conversations heading did past its pane at 18 pt.
#[gpui::test]
async fn a_prs_overview_wraps_its_rows_inside_a_narrow_panel(cx: &mut TestAppContext) {
    use crate::width_walk::{Page, frame, open};
    let (_fixture, _app, cx, _) = open(Page::GitHub, cx).await;
    let mut wrapped = Vec::new();
    for (interface, width) in [(13, 461.), (18, 461.), (13, 1480.), (18, 1480.)] {
        cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
        cx.simulate_resize(size(px(width), px(980.)));
        for _ in 0..3 {
            frame(cx);
        }
        let at = format!("{interface} pt in {width} px");
        let bounds = |cx: &mut VisualTestContext, selector: &'static str| {
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{at}: {selector}"))
        };
        let edge = bounds(cx, "github-panel-content");
        let slack = px(0.5);
        for (button, text) in [
            ("github-back-list", "github-pull-title"),
            ("github-previous", "github-page"),
            ("github-recovery-toggle", "github-passive-policy"),
        ] {
            let (button, text) = (bounds(cx, button), bounds(cx, text));
            assert!(
                text.right() <= edge.right() + slack && button.right() <= edge.right() + slack,
                "{at}: {button:?} and {text:?} lie inside the panel {edge:?}"
            );
            if text.top() >= button.bottom() {
                // Below its Button, at the panel's text inset.
                wrapped.push(at.clone());
                assert!(
                    (text.left() - (edge.left() + text_inset())).abs() < slack,
                    "{at}: {text:?} below {button:?} starts at the panel's text inset"
                );
            } else {
                // Beside it, where the Button's gap puts it.
                assert!(
                    text.left() >= button.right(),
                    "{at}: {text:?} beside {button:?}"
                );
            }
        }
        let pane = bounds(cx, "github-thread-section");
        let heading = bounds(cx, "github-conversations-heading");
        assert!(
            heading.right() <= pane.right() + slack,
            "{at}: the Conversations heading {heading:?} lies inside its pane {pane:?}"
        );
    }
    assert!(
        !wrapped.is_empty(),
        "a narrow panel wraps a label below its Button"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The panel's body cues what lies below its fold with the shared always-visible
/// scrollbar (`tags::ScrollCue`) only while it overflows: a PR's Files in a 1000 × 680
/// window overflow at 13 and 18 pt, and the thumb follows the body's offset in a gutter
/// clear of the rings of the controls at its right. The PR list with none loaded in a
/// 1480 × 1200 window fits: the body draws no scrollbar. Either way the content keeps
/// that gutter, the track and the ring's room, so nothing it holds moves as it comes to
/// overflow or to fit.
#[gpui::test]
async fn the_panel_cues_its_fold_only_while_its_body_overflows(cx: &mut TestAppContext) {
    use crate::tags::tests::{assert_scroll_cue, draw, set_interface_text_size};
    let (_fixture, app, cx) = repository_window(cx);
    // The dialog opens at rest, so the thumb is read where the track was measured.
    cx.update(|_, cx| {
        appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    let repo = cx.read(|cx| app.read(cx).repository.clone().unwrap());
    let panel = cx.update(|window, cx| {
        cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx))
    });
    app.read_with(cx, |app, _| app.operations.drain());
    cx.run_until_parked();
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| panel.close(window, cx));
        app.update(cx, |app, cx| app.open_github(window, cx));
    });
    settle_panel(&app, cx).await;
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let scroll = cx.read(|cx| panel.read(cx).review.body_scroll.clone());
    cx.simulate_resize(size(px(1480.), px(1200.)));
    draw(cx);
    // The content keeps the ring's room on its left and the gutter on its right.
    let gutter = crate::tags::ScrollCue::gutter();
    let keeps_gutter = |cx: &mut VisualTestContext| {
        let (body, content) = (
            cx.debug_bounds("github-panel").expect("the body"),
            cx.debug_bounds("github-panel-content")
                .expect("its content"),
        );
        (body.right() - room - gutter - content.right()).abs() < px(0.01)
            && (content.left() - (body.left() + room)).abs() < px(0.01)
    };
    for interface in [13, 18] {
        set_interface_text_size(cx, &app, interface);
        assert!(
            scroll.max_offset().y == px(0.) && cx.debug_bounds("github-panel-scrollbar").is_none(),
            "at {interface} pt the PR list fits the body, which draws no scrollbar"
        );
        assert!(
            keeps_gutter(cx),
            "at {interface} pt the fitting body's content keeps the gutter"
        );
    }
    set_interface_text_size(cx, &app, appearance::DEFAULT_INTERFACE_TEXT_SIZE);

    let pull = github::review::fixture_pull(false);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.rows = vec![pull.clone()];
            panel.pull = Some(pull);
            panel.review.files = files;
            panel.review.section = Section::Files;
            panel.review.show_list = false;
            panel.select_review_file(0, window, cx);
        })
    });
    settle_panel(&app, cx).await;
    cx.simulate_resize(size(px(1000.), px(680.)));
    draw(cx);
    let controls = [
        "github-panel-content",
        "github-inline-start",
        "github-account-options",
    ];
    assert_scroll_cue(cx, &app, &scroll, "github-panel", room, &controls);
    // Overflowing, the content keeps the same gutter, the track now drawn in it, and the
    // ring's room on its left.
    assert!(
        keeps_gutter(cx),
        "the overflowing body's content keeps the ring's room and the gutter {gutter:?}"
    );
    cx.update(|window, cx| window.close_dialog(cx));
}

/// The slice of [`list_edge_sizes`] each part of the walk runs, in the list's order, one
/// text size each; `the_parts_of_the_list_edge_walk_run_each_size_once` holds them to the
/// list, and each to its text size.
const LIST_EDGES_AT_13_PT: std::ops::Range<usize> = 0..4;

const LIST_EDGES_AT_17_PT: std::ops::Range<usize> = 4..8;

const LIST_EDGES_AT_18_PT: std::ops::Range<usize> = 8..12;

/// [`conversation_reveals_leave_no_line_cut_at_the_lists_edges_at`] 13 pt, in each of the
/// eight windows ([`LIST_EDGES_AT_13_PT`]).
#[gpui::test]
async fn conversation_reveals_leave_no_line_cut_at_the_lists_edges_at_13_pt(
    cx: &mut TestAppContext,
) {
    let sizes = &list_edge_sizes()[LIST_EDGES_AT_13_PT];
    conversation_reveals_leave_no_line_cut_at_the_lists_edges_at(sizes, cx).await;
}

/// [`conversation_reveals_leave_no_line_cut_at_the_lists_edges_at`] 17 pt, in each of the
/// eight windows ([`LIST_EDGES_AT_17_PT`]).
#[gpui::test]
async fn conversation_reveals_leave_no_line_cut_at_the_lists_edges_at_17_pt(
    cx: &mut TestAppContext,
) {
    let sizes = &list_edge_sizes()[LIST_EDGES_AT_17_PT];
    conversation_reveals_leave_no_line_cut_at_the_lists_edges_at(sizes, cx).await;
}

/// [`conversation_reveals_leave_no_line_cut_at_the_lists_edges_at`] 18 pt, in each of the
/// eight windows ([`LIST_EDGES_AT_18_PT`]).
#[gpui::test]
async fn conversation_reveals_leave_no_line_cut_at_the_lists_edges_at_18_pt(
    cx: &mut TestAppContext,
) {
    let sizes = &list_edge_sizes()[LIST_EDGES_AT_18_PT];
    conversation_reveals_leave_no_line_cut_at_the_lists_edges_at(sizes, cx).await;
}

/// The conversation list's reveals follow a change of text size beneath a list already
/// drawn: one window walks the last window of a text size and then the first of the
/// next, 13 pt in 500 × 490 then 17 pt in 430 × 490, and 17 pt in 500 × 490 then 18 pt in
/// 430 × 490, rows of [`list_edge_sizes`] in the walk's order, each walked as a part walks
/// it ([`conversation_reveals_leave_no_line_cut_at_the_lists_edges_at`]). The walk was one
/// test in one window, its 17 and 18 pt windows drawn after its 13 pt ones; each of its
/// three tests now opens a window of its own at one text size, where what a text kept of
/// its lines at another text size (`review::TextLines`) is never read, so a list whose
/// texts kept the line height they first drew at passes all three, while its reveals at
/// 17 pt in a 430 × 490 window leave the third conversation's permissions line,
/// 336.5..362, cut at the list's foot, 356.
#[gpui::test]
async fn conversation_reveals_leave_no_line_cut_after_a_text_size_change_in_one_window(
    cx: &mut TestAppContext,
) {
    let sizes = list_edge_sizes();
    let steps = [
        LIST_EDGES_AT_13_PT.end - 1,
        LIST_EDGES_AT_17_PT.start,
        LIST_EDGES_AT_17_PT.end - 1,
        LIST_EDGES_AT_18_PT.start,
    ]
    .map(|step| sizes[step]);
    assert!(
        steps.chunks(2).all(|pair| pair[0].0 != pair[1].0),
        "each second step changes the text size beneath the list: {steps:?}"
    );
    conversation_reveals_leave_no_line_cut_at_the_lists_edges_at(&steps, cx).await;
}

/// The three parts of the conversation list's walk run [`list_edge_sizes`] between them,
/// each size once and in the list's order, and each part runs the sizes of its own text
/// size, one at least: a size added to the list that no part takes fails here, as does
/// one two parts take, and one in the part named for another text size.
#[test]
fn the_parts_of_the_list_edge_walk_run_each_size_once() {
    let sizes = list_edge_sizes();
    let parts = [
        (13, LIST_EDGES_AT_13_PT),
        (17, LIST_EDGES_AT_17_PT),
        (18, LIST_EDGES_AT_18_PT),
    ];
    for (text, part) in &parts {
        let run = &sizes[part.clone()];
        assert!(!run.is_empty(), "the part at {text} pt runs no size");
        assert!(
            run.iter().all(|size| size.0 == *text),
            "the part at {text} pt runs another text size: {run:?}"
        );
    }
    let run: Vec<_> = parts
        .into_iter()
        .flat_map(|(_, part)| sizes[part].iter().copied())
        .collect();
    assert_eq!(run, sizes);
}

/// The caret the last frame drew inside `view`, an editor's viewport, after a fresh draw:
/// the one fill there at most 3 px wide and about as tall as a line of text. It marks the
/// row it stands on where the frame drew it, apart from the editor's record of its layout,
/// which the body reads ([`review::Blocks::lines`]).
fn drawn_caret(cx: &mut VisualTestContext, view: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    crate::tags::tests::draw(cx);
    let slack = px(0.5);
    let carets: Vec<Bounds<Pixels>> = quads(cx)
        .into_iter()
        .map(|(bounds, _)| bounds)
        .filter(|bounds| {
            bounds.size.width > px(0.)
                && bounds.size.width <= px(3.)
                && bounds.size.height >= px(8.)
                && bounds.size.height <= px(48.)
                && bounds.left() >= view.left() - slack
                && bounds.right() <= view.right() + slack
                && bounds.top() >= view.top() - slack
                && bounds.bottom() <= view.bottom() + slack
        })
        .collect();
    assert!(carets.len() <= 1, "one caret in {view:?}: {carets:?}");
    carets.first().copied()
}

/// A multi-line editor reports each of its rows as a line of the body, at 13 and 18 pt in
/// a 461 × 490 window, so no reveal of the body stops with a row of its text cut at either
/// edge: a PR's review summary, holding twelve lines of draft in its 130 px, and Overview's
/// opened-PR description, a 120 px read-only editor holding twelve lines of Markdown, each
/// walked row by row with the keyboard, the summary from its last row up and the
/// description from its first down, so each scrolls inside itself. Each row the frame
/// draws the caret on, whole in the editor and in the body, lies in one line of the body
/// no taller than two rows. The editors' rows once reported no lines, and the body's
/// reveals took an editor for room between lines, where either edge could stop (FU15-D's
/// review); the description reported none until FU18-F's review.
#[gpui::test]
async fn a_multi_line_editors_rows_are_lines_of_the_body(cx: &mut TestAppContext) {
    let (_fixture, _app, panel, pull, cx) = fixture_panel(cx).await;
    let summary = cx.read(|cx| panel.read(cx).body.clone());
    let text: String = (1..=12)
        .map(|line| format!("Line {line} of the text"))
        .collect::<Vec<_>>()
        .join("\n");
    let slack = px(0.5);
    for sizes in [(13, 461., 490.), (18, 461., 490.)] {
        for description in [false, true] {
            let at = format!(
                "{} at {} pt in {} × {}",
                if description {
                    "the description"
                } else {
                    "the summary"
                },
                sizes.0,
                sizes.1,
                sizes.2
            );
            show_overview(&panel, &pull, sizes, cx);
            let text = text.clone();
            let summary = summary.clone();
            // The editor's viewport, as it last painted.
            type Viewport = Box<dyn Fn(&App) -> Bounds<Pixels>>;
            let layout: Viewport = cx.update(|window, cx| {
                // An inactive window draws no caret.
                window.activate_window();
                panel.update(cx, |panel, cx| {
                    if description {
                        let editor = text::editor(&text, "markdown", None, window, cx);
                        panel.description = Some(editor.clone());
                        window.focus(&editor.read(cx).focus_handle(cx), cx);
                        Box::new(move |cx: &App| editor.read(cx).input_bounds()) as Viewport
                    } else {
                        summary.update(cx, |input, cx| input.set_value(text, window, cx));
                        panel.review.section = Section::Review;
                        window.focus(&summary.read(cx).focus_handle(cx), cx);
                        Box::new(move |cx: &App| summary.read(cx).input_bounds())
                    }
                })
            });
            for _ in 0..3 {
                crate::width_walk::frame(cx);
            }
            // The editor's top in view, where the body draws its rows above its foot.
            let part = if description {
                "github-part-description"
            } else {
                "github-review-summary"
            };
            let body = cx.debug_bounds("github-panel").expect("the body");
            let field = cx.debug_bounds(part).expect("the editor");
            let scroll = cx.read(|cx| panel.read(cx).review.body_scroll.clone());
            let offset = (scroll.offset().y - (field.top() - body.top() - px(20.)))
                .clamp(-scroll.max_offset().y, px(0.));
            scroll.set_offset(point(px(0.), offset));
            let key = if description { "down" } else { "up" };
            let (mut checked, mut tops) = (0, Vec::new());
            for row in 0..12 {
                if row > 0 {
                    cx.simulate_keystrokes(key);
                }
                for _ in 0..2 {
                    crate::width_walk::frame(cx);
                }
                let view = cx.read(|cx| layout(cx));
                let Some(caret) = drawn_caret(cx, view) else {
                    continue;
                };
                tops.push(caret.top());
                let body = cx.debug_bounds("github-panel").expect("the body");
                if caret.top() < body.top() - slack || caret.bottom() > body.bottom() + slack {
                    continue;
                }
                let lines = panel.read_with(cx, |panel, cx| panel.review.body_blocks.lines(cx));
                let held = lines.iter().any(|(top, bottom)| {
                    *top <= caret.top() + slack
                        && *bottom >= caret.bottom() - slack
                        && *bottom - *top < caret.size.height * 2.
                });
                assert!(
                    held,
                    "{at}, row {row}: the row the caret {caret:?} stands on is a line of the \
                     body: {lines:?}"
                );
                checked += 1;
            }
            assert!(
                checked >= 6,
                "{at}: the caret stood on {checked} rows in view"
            );
            // Past the rows in view, the caret stays at the editor's edge while its rows
            // scroll under it.
            assert!(
                tops.windows(2)
                    .any(|pair| (pair[0] - pair[1]).abs() < slack),
                "{at}: the editor scrolls inside itself as the caret moves: {tops:?}"
            );
        }
    }
}

/// A row a multi-line editor draws below its viewport, starting in its bottom padding, is a
/// line of the body inside the editor's box, at 13 and 18 pt in a 461 × 490 window: the
/// review summary, scrolled so its ninth row starts 2 px below its viewport, its caret on
/// that row. The body counted rows only to the viewport's foot, so a reveal could stop with
/// the body's edge through that row's text in the padding (FU20-GH2's review: the summary
/// scrolled 14 px at 13 pt drew the row from 228.5 px, its viewport ending at 226.5 and its
/// box at 235.5).
#[gpui::test]
async fn an_editors_row_in_its_bottom_padding_is_a_line_of_the_body(cx: &mut TestAppContext) {
    let (_fixture, _app, panel, pull, cx) = fixture_panel(cx).await;
    let summary = cx.read(|cx| panel.read(cx).body.clone());
    let rows: Vec<String> = (1..=12)
        .map(|line| format!("Line {line} of the text"))
        .collect();
    let scroll = cx.read(|cx| panel.read(cx).review.body_scroll.clone());
    let slack = px(0.5);
    for interface in [13, 18] {
        let at = format!("the summary at {interface} pt in 461 × 490");
        show_overview(&panel, &pull, (interface, 461., 490.), cx);
        cx.update(|window, cx| {
            // An inactive window draws no caret.
            window.activate_window();
            panel.update(cx, |panel, _| panel.review.section = Section::Review);
            let text = rows.join("\n");
            summary.update(cx, |input, cx| {
                input.set_value(text, window, cx);
                input.set_selected_range(0..0, cx);
            });
            window.focus(&summary.read(cx).focus_handle(cx), cx);
        });
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
        // The summary's top 20 px below the body's top.
        let body = cx.debug_bounds("github-panel").expect("the body");
        let field = cx
            .debug_bounds("github-review-summary")
            .expect("the editor");
        let offset = (scroll.offset().y - (field.top() - body.top() - px(20.)))
            .clamp(-scroll.max_offset().y, px(0.));
        scroll.set_offset(point(px(0.), offset));
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
        // The first row below the viewport's foot starts 2 px below it, the caret on it.
        let (view, line) = cx.read(|cx| {
            let summary = summary.read(cx);
            (
                summary.input_bounds(),
                summary.line_height().expect("painted"),
            )
        });
        let row = ((view.size.height + px(2.)) / line).ceil() as usize;
        let by = line * row as f32 - view.size.height - px(2.);
        let start: usize = rows[..row].iter().map(|text| text.len() + 1).sum();
        cx.update(|_, cx| {
            summary.update(cx, |editor, cx| {
                editor.set_selected_range(start..start, cx);
                editor.set_scroll_offset(point(px(0.), -by), cx);
            })
        });
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
        let view = cx.read(|cx| summary.read(cx).input_bounds());
        let field = cx
            .debug_bounds("github-review-summary")
            .expect("the editor");
        crate::tags::tests::draw(cx);
        let carets: Vec<Bounds<Pixels>> = quads(cx)
            .into_iter()
            .map(|(bounds, _)| bounds)
            .filter(|bounds| {
                bounds.size.width > px(0.)
                    && bounds.size.width <= px(3.)
                    && bounds.size.height >= px(8.)
                    && bounds.size.height <= px(48.)
                    && bounds.left() >= view.left() - slack
                    && bounds.right() <= view.right() + slack
                    && bounds.top() >= view.bottom() - slack
                    && bounds.top() < field.bottom()
            })
            .collect();
        let [caret] = carets[..] else {
            panic!("{at}: one caret below the viewport {view:?} in {field:?}: {carets:?}");
        };
        let body = cx.debug_bounds("github-panel").expect("the body");
        assert!(
            field.bottom() < body.bottom(),
            "{at}: the summary {field:?} ends inside the body {body:?}"
        );
        let lines = panel.read_with(cx, |panel, cx| panel.review.body_blocks.lines(cx));
        assert!(
            lines.iter().any(|(top, bottom)| {
                *top <= caret.top() + slack
                    && *bottom >= caret.bottom().min(field.bottom()) - slack
                    && *bottom <= field.bottom() + slack
            }),
            "{at}: the row the caret {caret:?} stands on below the viewport {view:?} is a \
             line of the body inside the summary {field:?}: {lines:?}"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A row a multi-line editor has scrolled partly out of its viewport is a whole line of the
/// body, at 13 and 18 pt in a 461 × 490 window, cut only where a clip inside the body cuts
/// it: the editor clips its rows only sideways, so the row draws whole into the editor's
/// padding, where the body counted only the part inside the viewport, and a reveal could
/// stop with the body's edge at the viewport's edge, through the row's text in the padding
/// (FU20-GH's review). The review summary, scrolled 4 px inside itself, reports its first
/// row from the top the frame draws the caret at, in the summary's top padding; Source,
/// scrolled 4 px past its 8 px top padding, reports its first row from the top of the clip
/// it lies in, which cuts the row's top above it.
#[gpui::test]
async fn an_editors_row_in_its_padding_is_a_whole_line_of_the_body(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    let summary = cx.read(|cx| panel.read(cx).body.clone());
    let text: String = (1..=12)
        .map(|line| format!("Line {line} of the text"))
        .collect::<Vec<_>>()
        .join("\n");
    let scroll = cx.read(|cx| panel.read(cx).review.body_scroll.clone());
    let slack = px(0.5);
    for interface in [13, 18] {
        for source in [false, true] {
            let at = format!(
                "{} at {interface} pt in 461 × 490",
                if source { "Source" } else { "the summary" }
            );
            show_overview(&panel, &pull, (interface, 461., 490.), cx);
            if source {
                let (pull, files) = (pull.clone(), files.clone());
                cx.update(|window, cx| {
                    panel.update(cx, |panel, cx| {
                        panel.pull = Some(pull);
                        panel.review.section = Section::Files;
                        panel.review.files = files;
                        panel.review.selected_file = None;
                        panel.select_review_file(0, window, cx);
                    })
                });
                settle_panel(&app, cx).await;
                cx.update(|window, cx| {
                    panel.update(cx, |panel, cx| panel.review_source(1, window, cx))
                });
                settle_panel(&app, cx).await;
            }
            // The editor focused, its caret on its first row, and how to scroll it and read
            // its viewport as it last painted.
            type Scroll = Box<dyn Fn(Pixels, &mut App)>;
            type Viewport = Box<dyn Fn(&App) -> Bounds<Pixels>>;
            let (scroll_to, layout, part): (Scroll, Viewport, &'static str) =
                cx.update(|window, cx| {
                    // An inactive window draws no caret.
                    window.activate_window();
                    if source {
                        let editor = panel.read(cx).review.source.clone().expect("Source");
                        editor.update(cx, |editor, cx| editor.set_selected_range(0..0, cx));
                        window.focus(&editor.read(cx).focus_handle(cx), cx);
                        let scrolled = editor.clone();
                        (
                            Box::new(move |by: Pixels, cx: &mut App| {
                                scrolled.update(cx, |editor, cx| {
                                    editor.set_scroll_offset(point(px(0.), -by), cx)
                                })
                            }) as Scroll,
                            Box::new(move |cx: &App| editor.read(cx).input_bounds()) as Viewport,
                            "github-source-patch",
                        )
                    } else {
                        panel.update(cx, |panel, _| panel.review.section = Section::Review);
                        let text = text.clone();
                        summary.update(cx, |input, cx| {
                            input.set_value(text, window, cx);
                            input.set_selected_range(0..0, cx);
                        });
                        window.focus(&summary.read(cx).focus_handle(cx), cx);
                        let (scrolled, read) = (summary.clone(), summary.clone());
                        (
                            Box::new(move |by: Pixels, cx: &mut App| {
                                scrolled.update(cx, |editor, cx| {
                                    editor.set_scroll_offset(point(px(0.), -by), cx)
                                })
                            }) as Scroll,
                            Box::new(move |cx: &App| read.read(cx).input_bounds()) as Viewport,
                            "github-review-summary",
                        )
                    }
                });
            for _ in 0..3 {
                crate::width_walk::frame(cx);
            }
            // The editor's top 20 px below the body's top.
            let body = cx.debug_bounds("github-panel").expect("the body");
            let field = cx.debug_bounds(part).expect("the editor");
            let offset = (scroll.offset().y - (field.top() - body.top() - px(20.)))
                .clamp(-scroll.max_offset().y, px(0.));
            scroll.set_offset(point(px(0.), offset));
            for _ in 0..3 {
                crate::width_walk::frame(cx);
            }
            // Past its top padding, 8 px, in Source.
            let by = if source { px(12.) } else { px(4.) };
            cx.update(|_, cx| scroll_to(by, cx));
            for _ in 0..3 {
                crate::width_walk::frame(cx);
            }
            let view = cx.read(|cx| layout(cx));
            // The caret on the first row, drawn above the viewport's top by the scroll.
            crate::tags::tests::draw(cx);
            let carets: Vec<Bounds<Pixels>> = quads(cx)
                .into_iter()
                .map(|(bounds, _)| bounds)
                .filter(|bounds| {
                    bounds.size.width > px(0.)
                        && bounds.size.width <= px(3.)
                        && bounds.size.height >= px(8.)
                        && bounds.size.height <= px(48.)
                        && bounds.left() >= view.left() - slack
                        && bounds.right() <= view.right() + slack
                        && bounds.bottom() > view.top()
                        && bounds.top() < view.top()
                })
                .collect();
            let [caret] = carets[..] else {
                panic!("{at}: one caret across the viewport's top {view:?}: {carets:?}");
            };
            assert!(
                caret.top() < view.top() - slack * 2.,
                "{at}: the editor scrolled its first row {caret:?} partly above its \
                 viewport {view:?}"
            );
            let body = cx.debug_bounds("github-panel").expect("the body");
            assert!(
                caret.top() > body.top() && caret.bottom() < body.bottom(),
                "{at}: the row {caret:?} lies inside the body {body:?}"
            );
            // Where the row shows: in the summary, above the viewport's top, from the row's
            // top above the caret's; in Source, from the top of the clip that cuts it.
            let clip = source.then(|| {
                let clip = cx
                    .debug_bounds("github-source-text")
                    .expect("Source's clip");
                assert!(
                    clip.top() > caret.top() + slack && clip.top() < view.top() - slack,
                    "{at}: Source's clip {clip:?} cuts the row {caret:?} above the viewport \
                     {view:?}"
                );
                clip.top()
            });
            let lines = panel.read_with(cx, |panel, cx| panel.review.body_blocks.lines(cx));
            assert!(
                lines.iter().any(|(top, bottom)| {
                    let from = match clip {
                        Some(clip) => (*top - clip).abs() <= slack,
                        None => *top <= caret.top() + slack && *top < view.top() - slack,
                    };
                    from && *bottom >= caret.bottom() - slack
                        && *bottom - *top < caret.size.height * 2.
                }),
                "{at}: the row the caret {caret:?} stands on is a line of the body from \
                 {clip:?} or above the viewport {view:?}: {lines:?}"
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}
