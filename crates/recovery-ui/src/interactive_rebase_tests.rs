use crate::interactive_rebase::{
    ACTIONS, Frame, InteractiveRebaseHost, ROW_HEIGHT, RebaseForm, SEQUENCE_HEIGHT,
    build_rebase_dialog,
};
use crate::test_support::{
    TestRecoveryHost, TestWindowRoot, assert_room_for_rings, draw, git, holds, init_window,
    painted_thumb, rendered, set_interface_text_size, tagged_repository,
};
use gitturtle_core::GitRepository;
use gitturtle_ui::{
    appearance::{self, palette},
    test_support::sweep,
};
use gpui_kit::{
    App, AppContext as _, Bounds, Entity, Focusable as _, Modifiers, Pixels, Point, ScaledPixels,
    ScrollDelta, ScrollEvent, ScrollStrategy, Size, TestAppContext, TouchPhase, VisualTestContext,
    Window, component::WindowExt as _, point, px, rgb, size,
};
use std::{path::Path, rc::Rc};

fn open_rebase_dialog(
    host: &Rc<TestRecoveryHost>,
    repo: &GitRepository,
    draft: Option<&Entity<RebaseForm>>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<RebaseForm> {
    let path = Some(repo.path().to_owned());
    let form = draft.cloned().unwrap_or_else(|| {
        let host_trait: Rc<dyn InteractiveRebaseHost> = Rc::clone(host) as _;
        let path_clone = path.clone();
        cx.new(|cx| RebaseForm::new(host_trait, path_clone, "HEAD~1".into(), window, cx))
    });
    let first = form.update(cx, |draft, cx| {
        draft.pending = false;
        draft.closed = false;
        draft.body.reveal_next_focus();
        draft.fit.reveal.set(true);
        draft.first_focus(cx)
    });
    let host_trait: Rc<dyn InteractiveRebaseHost> = Rc::clone(host) as _;
    let shown = form.clone();
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        build_rebase_dialog(
            dialog,
            Rc::clone(&host_trait),
            path.clone(),
            shown.clone(),
            window,
            cx,
        )
    });
    first.focus(window, cx);
    window.refresh();
    form
}

fn frames(cx: &mut VisualTestContext, form: &Entity<RebaseForm>) -> Vec<Frame> {
    form.read_with(cx, |form, _| {
        std::mem::take(&mut *form.painted.borrow_mut())
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    Click,
    Enter,
}

struct Loaded {
    frames: Vec<Frame>,
    load: Option<Bounds<Pixels>>,
}

fn assert_arrives_whole(
    frames: &[Frame],
    height: Pixels,
    room: Pixels,
    load: Option<Bounds<Pixels>>,
    at: &str,
) {
    let start = frames
        .iter()
        .position(|frame| frame.list.is_some())
        .unwrap_or_else(|| panic!("{at}: a frame draws the sequence: {frames:?}"));
    let count = frames.len() - start;
    for (index, frame) in frames[start..].iter().enumerate() {
        let list = frame
            .list
            .unwrap_or_else(|| panic!("{at}: frame {index} of the plan draws the sequence"));
        assert!(
            frame.on_sequence,
            "{at}: frame {index}: the sequence holds focus"
        );
        assert_eq!(
            list.size.height, height,
            "{at}: frame {index} of {count} draws the sequence {height:?} tall, {list:?}"
        );
        assert!(
            lies_inside(list, room, frame.viewport),
            "{at}: frame {index} of {count} draws the sequence with its ring's room, \
             {:?}, outside the body, {:?}, at offset {:?}",
            list.dilate(room),
            frame.viewport,
            frame.offset
        );
        let first = frame
            .first
            .unwrap_or_else(|| panic!("{at}: frame {index} draws the first commit"));
        assert!(
            first.top() >= list.top()
                && first.bottom() <= list.bottom()
                && lies_inside(first, px(0.), frame.viewport),
            "{at}: frame {index} draws the first commit, {first:?}, whole inside the \
             sequence, {list:?}, and the body, {:?}",
            frame.viewport
        );
        if load.is_some() {
            assert_eq!(
                frame.load_in_content(),
                load,
                "{at}: frame {index} of {count}: Load commits lies where it was pressed"
            );
        }
    }
}

const STOPS: [&str; 13] = [
    "rebase-base-field",
    "load-rebase-commits",
    "rebase-action-pick",
    "rebase-action-reword",
    "rebase-action-edit",
    "rebase-action-squash",
    "rebase-action-fixup",
    "rebase-action-drop",
    "rebase-move-up",
    "rebase-move-down",
    "rebase-list-focus",
    "acknowledge-rebase-published",
    "review-interactive-rebase",
];

const LOADED_STOPS: [&str; 11] = [
    "rebase-base-field",
    "load-rebase-commits",
    "rebase-action-pick",
    "rebase-action-reword",
    "rebase-action-edit",
    "rebase-action-squash",
    "rebase-action-fixup",
    "rebase-action-drop",
    "rebase-move-down",
    "rebase-list-focus",
    "acknowledge-rebase-published",
];

fn published_repository(directory: &Path) -> GitRepository {
    published_series(directory, 4)
}

fn published_series(directory: &Path, commits: usize) -> GitRepository {
    let repo = tagged_repository(&directory.join("repository"));
    let named = [
        "Touch every module",
        "Add the wide flag line",
        "Add two large noise images",
        "Rework the blend notes",
    ];
    let subjects = std::iter::once("Base".to_owned()).chain((0..commits).map(|index| {
        named.get(index).map_or_else(
            || format!("Tune step {index}"),
            |subject| (*subject).to_owned(),
        )
    }));
    for subject in subjects {
        git(
            repo.path(),
            &["commit", "--quiet", "--allow-empty", "-m", &subject],
        );
        if subject == "Base" {
            git(repo.path(), &["tag", "base"]);
        }
    }
    git(
        repo.path(),
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    repo
}

async fn open_rebase_window<'a>(
    cx: &'a mut TestAppContext,
    repo: &GitRepository,
) -> (
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    &'a mut VisualTestContext,
) {
    let host = TestRecoveryHost::rc(Some(repo.clone()));
    let (root, cx) = init_window(cx);
    let (ring, root_focus) = cx.read(|cx| {
        let root = root.read(cx);
        (root.focus_ring.clone(), root.focus.clone())
    });
    let mut state = host.state.borrow_mut();
    state.focus_ring = Some(ring);
    state.root_focus = Some(root_focus);
    drop(state);
    (host, root, cx)
}

async fn loaded_from_form<'a>(
    cx: &'a mut TestAppContext,
    repo: &GitRepository,
    size: Size<Pixels>,
    interface: u8,
    load_in: Option<Size<Pixels>>,
    press_load: Press,
) -> (
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    Entity<RebaseForm>,
    &'a mut VisualTestContext,
    Loaded,
) {
    let (host, root, cx) = open_rebase_window(cx, repo).await;
    cx.simulate_resize(size);
    set_interface_text_size(cx, &root, interface);
    let form = cx.update(|window, cx| open_rebase_dialog(&host, repo, None, window, cx));
    draw(cx);
    let base = form.read_with(cx, |form, _| form.base.clone());
    assert!(
        cx.update(|window, cx| base.read(cx).focus_handle(cx).is_focused(window)),
        "the form opens in its base field"
    );
    cx.update(|window, cx| base.update(cx, |input, cx| input.set_value("base", window, cx)));
    draw(cx);
    if let Some(size) = load_in {
        cx.simulate_resize(size);
        draw(cx);
    }
    if press_load == Press::Enter {
        cx.simulate_keystrokes("tab");
        draw(cx);
        assert_eq!(
            focused_stop(cx, &form),
            Some("load-rebase-commits"),
            "Tab from the base field"
        );
    }
    let load = frames(cx, &form).last().and_then(Frame::load_in_content);
    assert!(load.is_some(), "the body draws Load commits");
    match press_load {
        Press::Click => {
            let load = rendered(cx, "load-rebase-commits");
            cx.simulate_click(load.center(), Modifiers::default());
        }
        Press::Enter => cx.simulate_keystrokes("enter"),
    }
    host.drain_operations();
    draw(cx);
    form.read_with(cx, |form, _| {
        assert!(
            form.error.is_none() && !form.steps.is_empty(),
            "the plan loaded: {:?}",
            form.error
        );
        assert_eq!(form.selected, 0, "on its first commit");
    });
    let frames = frames(cx, &form);
    (host, root, form, cx, Loaded { frames, load })
}

fn focused_stop(cx: &mut VisualTestContext, form: &Entity<RebaseForm>) -> Option<&'static str> {
    cx.update(|window, cx| {
        let form = form.read(cx);
        STOPS.into_iter().find(|stop| {
            let focus = match *stop {
                "rebase-base-field" => form.base.read(cx).focus_handle(cx),
                "rebase-list-focus" => form.focus.clone(),
                stop => match stop.strip_prefix("rebase-action-") {
                    Some(action) => {
                        let index = ACTIONS
                            .iter()
                            .position(|each| each.label().to_lowercase() == action)
                            .expect("an action");
                        form.body.focus(("rebase-action", index), cx)
                    }
                    None => form.body.focus(stop, cx),
                },
            };
            focus.is_focused(window)
        })
    })
}

type Clipped = (Bounds<Pixels>, Bounds<Pixels>);

fn side_scrollbar(cx: &mut VisualTestContext) -> (Bounds<Pixels>, Vec<Clipped>) {
    let track = rendered(cx, "rebase-plan-scrollbar");
    let fills = cx.update(|window, _| {
        let scale = window.scale_factor();
        let logical = |bounds: Bounds<ScaledPixels>| {
            Bounds::from_corners(
                point(
                    px(bounds.left().as_f32() / scale),
                    px(bounds.top().as_f32() / scale),
                ),
                point(
                    px(bounds.right().as_f32() / scale),
                    px(bounds.bottom().as_f32() / scale),
                ),
            )
        };
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| !quad.background.is_transparent())
            .map(|quad| (logical(quad.bounds), logical(quad.content_mask.bounds)))
            .filter(|(fill, _)| holds(track, *fill))
            .collect()
    });
    (track, fills)
}

fn assert_full_width(cx: &mut VisualTestContext, viewport: Bounds<Pixels>, room: Pixels, at: &str) {
    let list = rendered(cx, "rebase-list-focus");
    assert!(
        (list.right() - (viewport.right() - room)).abs() < px(0.01),
        "{at}: the sequence {list:?} spans the body's width, {viewport:?}, less its ring's room"
    );
    for stop in STOPS {
        let Some(drawn) = cx.debug_bounds(stop) else {
            continue;
        };
        let ring = drawn.dilate(room);
        assert!(
            ring.right() <= viewport.right() + px(0.01),
            "{at}: {stop} with its ring, {ring:?}, lies past the body's right, {viewport:?}"
        );
    }
}

fn lies_inside(drawn: Bounds<Pixels>, room: Pixels, viewport: Bounds<Pixels>) -> bool {
    let ring = drawn.dilate(room);
    let slack = px(0.01);
    ring.top() + slack >= viewport.top() && ring.bottom() <= viewport.bottom() + slack
}

fn walk(
    cx: &mut VisualTestContext,
    form: &Entity<RebaseForm>,
    key: &str,
    at: &str,
    still: Option<(Bounds<Pixels>, Bounds<Pixels>)>,
) -> Vec<&'static str> {
    let body = form.read_with(cx, |form, _| form.body.clone());
    let room = cx.read(appearance::button_ring_room);
    cx.update(|window, cx| {
        body.scroll().set_offset(Point::default());
        form.read(cx)
            .base
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
    });
    draw(cx);
    assert_eq!(focused_stop(cx, form), Some("rebase-base-field"), "{at}");
    let mut visited = Vec::new();
    if key == "tab" {
        visited.push("rebase-base-field");
    }
    for _ in 0..STOPS.len() + 4 {
        body.take_painted();
        frames(cx, form);
        cx.simulate_keystrokes(key);
        draw(cx);
        if let Some((list, load)) = still {
            let painted = frames(cx, form);
            assert!(!painted.is_empty(), "{at}: {key} paints the body");
            for (index, frame) in painted.iter().enumerate() {
                assert_eq!(
                    (frame.offset, frame.list, frame.load_in_content()),
                    (px(0.), Some(list), Some(load)),
                    "{at}: frame {index} after {key} scrolls the body or moves the \
                     sequence or Load commits"
                );
            }
        }
        let Some(stop) = focused_stop(cx, form) else {
            if key == "tab" {
                break;
            }
            continue;
        };
        if visited.contains(&stop) {
            break;
        }
        let viewport = rendered(cx, "rebase-plan-scroll");
        let drawn = rendered(cx, stop);
        assert!(
            lies_inside(drawn, room, viewport),
            "{at}: after {key}, {stop} with its ring, {:?}, lies outside the body, \
             {viewport:?}",
            drawn.dilate(room)
        );
        let frames = body.take_painted();
        assert!(
            !frames.is_empty(),
            "{at}: {key} onto {stop} paints the body"
        );
        for (index, frame) in frames.iter().enumerate() {
            let control = frame
                .control
                .unwrap_or_else(|| panic!("{at}: frame {index} after {key} draws {stop}"));
            assert!(
                lies_inside(control, room, frame.viewport),
                "{at}: frame {index} after {key} paints {stop} with its ring, {:?}, \
                 outside the body, {:?}",
                control.dilate(room),
                frame.viewport
            );
        }
        visited.push(stop);
        if stop == "rebase-base-field" {
            break;
        }
    }
    visited
}

fn assert_every_frame_final(painted: &[Frame], height: Pixels, room: Pixels, at: &str) {
    assert!(!painted.is_empty(), "{at}: the change paints the body");
    assert!(
        painted.iter().all(|frame| frame.list.is_some()),
        "{at}: every frame draws the sequence: {painted:?}"
    );
    assert_arrives_whole(painted, height, room, None, at);
}

fn wheel_over(cx: &mut VisualTestContext, selector: &'static str, dy: Pixels) {
    turn_over(cx, selector, ScrollDelta::Pixels(point(px(0.), dy)));
}

fn turn_over(cx: &mut VisualTestContext, selector: &'static str, delta: ScrollDelta) {
    let viewport = rendered(cx, "rebase-plan-scroll");
    let shown = rendered(cx, selector).intersect(&viewport);
    assert!(
        shown.size.height > px(1.),
        "the body, {viewport:?}, shows {selector}"
    );
    cx.simulate_event(ScrollEvent {
        position: shown.center(),
        delta,
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: Default::default(),
    });
    draw(cx);
}

#[gpui_kit::test]
async fn load_commits_and_tab_show_each_stop_whole_in_a_half_tile_at_18_pt(
    cx: &mut TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let repo = published_repository(directory.path());
    let (_host, root, form, cx, loaded) =
        loaded_from_form(cx, &repo, size(px(461.), px(490.)), 18, None, Press::Click).await;
    let body = form.read_with(cx, |form, _| form.body.clone());
    let room = cx.read(appearance::button_ring_room);
    let at = "461 × 490 at 18 pt";

    assert_eq!(
        focused_stop(cx, &form),
        Some("rebase-list-focus"),
        "{at}: Load commits focuses the sequence"
    );
    let height = rendered(cx, "rebase-list-focus").size.height;
    assert_arrives_whole(&loaded.frames, height, room, loaded.load, at);
    let viewport = rendered(cx, "rebase-plan-scroll");
    let list = rendered(cx, "rebase-list-focus");
    assert_eq!(
        height,
        viewport.size.height - room * 2.,
        "{at}: the sequence takes what the body's view holds with its ring's room"
    );
    assert!(
        height < SEQUENCE_HEIGHT,
        "{at}: the view is short of 220 px"
    );
    let first = rendered(cx, "rebase-commit-0");
    for (name, drawn) in [("the sequence", list), ("its first commit", first)] {
        assert!(
            drawn.size.width > px(0.) && drawn.size.height > px(0.),
            "{at}: {name} is drawn, {drawn:?}"
        );
        assert!(
            lies_inside(drawn, room, viewport),
            "{at}: {name} with its ring's room, {:?}, lies inside the body, {viewport:?}",
            drawn.dilate(room)
        );
    }
    assert!(
        first.top() >= list.top() && first.bottom() <= list.bottom(),
        "{at}: the first commit {first:?} lies inside the sequence {list:?}"
    );
    assert!(
        body.scroll().offset().y < px(0.),
        "{at}: Load commits scrolled the body to the sequence"
    );

    assert!(
        body.scroll().max_offset().y > px(0.),
        "{at}: the loaded form is taller than its body"
    );
    let (track, fills) = side_scrollbar(cx);
    assert!(
        (track.left() - viewport.right()).abs() < px(0.01),
        "{at}: the track {track:?} starts at the body's right edge, {viewport:?}"
    );
    let thumb = painted_thumb(cx, track)
        .unwrap_or_else(|| panic!("{at}: the scrollbar paints its thumb in {track:?}"));
    let side = cx.update(|window, cx| gpui_kit::component::dialog::dialog_side_padding(window, cx));
    assert!(
        thumb.right() <= viewport.right() - room + side + px(0.01),
        "{at}: the thumb {thumb:?} lies in the dialog's {side:?} side padding, beside the \
         body {viewport:?}"
    );
    let (_, clip) = fills
        .into_iter()
        .find(|(fill, _)| *fill == thumb)
        .unwrap_or_else(|| panic!("{at}: the thumb {thumb:?} is a fill in {track:?}"));
    assert!(
        holds(clip, thumb),
        "{at}: a clip, {clip:?}, cuts the thumb {thumb:?}"
    );
    let thumb_left = thumb.left();
    assert!(
        viewport.right() <= thumb_left,
        "{at}: the body's viewport ends at {:?} left of the scrollbar at {:?}",
        viewport.right(),
        thumb_left
    );
    assert_full_width(cx, viewport, room, at);

    cx.update(|window, _| {
        body.scroll().set_offset(Point::default());
        window.refresh();
    });
    draw(cx);
    let viewport = rendered(cx, "rebase-plan-scroll");
    for stop in ["rebase-list-focus", "acknowledge-rebase-published"] {
        let drawn = rendered(cx, stop);
        assert!(
            drawn.top() >= viewport.bottom(),
            "{at}: with the body at its top, {stop} {drawn:?} starts below its fold, \
             {viewport:?}"
        );
    }

    assert_eq!(
        walk(cx, &form, "tab", at, None),
        LOADED_STOPS,
        "{at}: Tab's stops"
    );
    let mut backward = LOADED_STOPS.to_vec();
    backward.reverse();
    assert_eq!(
        walk(cx, &form, "shift-tab", at, None),
        backward,
        "{at}: Shift+Tab's stops"
    );

    for _ in 0..4 {
        cx.simulate_keystrokes("shift-tab");
        draw(cx);
        if focused_stop(cx, &form) == Some("acknowledge-rebase-published") {
            break;
        }
    }
    assert_eq!(
        focused_stop(cx, &form),
        Some("acknowledge-rebase-published"),
        "{at}: Shift+Tab from the footer"
    );
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(
        form.read_with(cx, |form, _| form.acknowledged),
        "{at}: Enter acknowledges"
    );
    let mut acknowledged = LOADED_STOPS.to_vec();
    acknowledged.push("review-interactive-rebase");
    assert_eq!(
        walk(cx, &form, "tab", at, None),
        acknowledged,
        "{at}: Tab's stops, acknowledged"
    );
    acknowledged.reverse();
    assert_eq!(
        walk(cx, &form, "shift-tab", at, None),
        acknowledged,
        "{at}: Shift+Tab's stops, acknowledged"
    );

    let focus = cx.read(|cx| root.read(cx).focus.clone());
    let mut failures = Vec::new();
    sweep::walk_root(&focus, cx, "Edit local commits", 18, &mut failures);
    sweep::walk_root_back(&focus, cx, "Edit local commits", 18, &mut failures);
    sweep::assert_whole(failures);
}

#[gpui_kit::test]
async fn load_commits_in_a_wide_window_at_13_pt_moves_nothing(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let repo = published_repository(directory.path());
    let (_host, _root, form, cx, loaded) =
        loaded_from_form(cx, &repo, size(px(1480.), px(973.)), 13, None, Press::Click).await;
    let body = form.read_with(cx, |form, _| form.body.clone());
    let room = cx.read(appearance::button_ring_room);
    let at = "1,480 × 973 at 13 pt";

    assert_eq!(
        focused_stop(cx, &form),
        Some("rebase-list-focus"),
        "{at}: Load commits focuses the sequence"
    );
    assert_arrives_whole(&loaded.frames, SEQUENCE_HEIGHT, room, loaded.load, at);
    let resting = loaded.frames.last().expect("the plan paints the body");
    let still = (
        resting.list.expect("the sequence"),
        resting.load_in_content().expect("Load commits"),
    );
    for (index, frame) in loaded.frames.iter().enumerate() {
        assert_eq!(frame.offset, px(0.), "{at}: frame {index} scrolls the body");
        if frame.list.is_some() {
            assert_eq!(
                frame.list,
                Some(still.0),
                "{at}: frame {index} moves the sequence"
            );
        }
    }
    let viewport = rendered(cx, "rebase-plan-scroll");
    for drawn in [
        "rebase-list-focus",
        "rebase-commit-0",
        "rebase-keyboard-help-0",
    ] {
        let bounds = rendered(cx, drawn);
        assert!(
            bounds.size.height > px(0.) && lies_inside(bounds, room, viewport),
            "{at}: {drawn} {bounds:?} is drawn whole inside the body, {viewport:?}"
        );
    }
    assert_eq!(
        rendered(cx, "rebase-list-focus").size.height,
        SEQUENCE_HEIGHT,
        "{at}: the sequence keeps its height"
    );
    assert_eq!(
        body.scroll().max_offset().y,
        px(0.),
        "{at}: the loaded form fits its body"
    );
    assert_eq!(body.scroll().offset().y, px(0.), "{at}");
    let (track, fills) = side_scrollbar(cx);
    assert!(
        fills.is_empty(),
        "{at}: the body paints no scrollbar, yet {track:?} holds {fills:?}"
    );
    assert_full_width(cx, viewport, room, at);
    let resting: Vec<_> = STOPS.iter().map(|stop| rendered(cx, stop)).collect();

    assert_eq!(
        walk(cx, &form, "tab", at, Some(still)),
        LOADED_STOPS,
        "{at}: Tab's stops"
    );
    let mut backward = LOADED_STOPS.to_vec();
    backward.reverse();
    assert_eq!(
        walk(cx, &form, "shift-tab", at, Some(still)),
        backward,
        "{at}: Shift+Tab's stops"
    );
    assert_eq!(body.scroll().offset().y, px(0.), "{at}: nothing scrolled");
    let walked: Vec<_> = STOPS.iter().map(|stop| rendered(cx, stop)).collect();
    assert_eq!(walked, resting, "{at}: no stop moved");
}

#[gpui_kit::test]
async fn load_commits_by_enter_and_reopening_lay_out_the_final_sequence_at_18_pt(
    cx: &mut TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let repo = published_repository(directory.path());
    let (host, _root, form, cx, loaded) =
        loaded_from_form(cx, &repo, size(px(461.), px(490.)), 18, None, Press::Enter).await;
    let room = cx.read(appearance::button_ring_room);
    let at = "461 × 490 at 18 pt, by Enter";
    let viewport = rendered(cx, "rebase-plan-scroll");
    let height = rendered(cx, "rebase-list-focus").size.height;
    assert_eq!(
        height,
        viewport.size.height - room * 2.,
        "{at}: the sequence takes what the body's view holds with its ring's room"
    );
    assert!(
        height < SEQUENCE_HEIGHT,
        "{at}: the view is short of 220 px"
    );
    assert_arrives_whole(&loaded.frames, height, room, loaded.load, at);

    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    frames(cx, &form);
    cx.update(|window, cx| open_rebase_dialog(&host, &repo, Some(&form), window, cx));
    draw(cx);
    assert_eq!(
        focused_stop(cx, &form),
        Some("rebase-list-focus"),
        "{at}: the form reopens on its sequence"
    );
    let reopened = frames(cx, &form);
    assert!(
        reopened.first().is_some_and(|frame| frame.list.is_some()),
        "{at}: the reopened form's first frame draws the sequence: {reopened:?}"
    );
    assert_arrives_whole(&reopened, height, room, loaded.load, "reopened");
}

#[gpui_kit::test]
async fn a_short_window_keeps_two_rows_of_the_sequence_revealed_by_its_top(
    cx: &mut TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let repo = published_repository(directory.path());
    let (_host, _root, _form, cx, loaded) = loaded_from_form(
        cx,
        &repo,
        size(px(461.), px(490.)),
        18,
        Some(size(px(461.), px(330.))),
        Press::Click,
    )
    .await;
    let room = cx.read(appearance::button_ring_room);
    let at = "461 × 330 at 18 pt";
    let rows = appearance::ui_size(ROW_HEIGHT) * 2. + px(2.);
    let snapped = cx.update(|window, _| window.pixel_snap(rows));
    let viewport = rendered(cx, "rebase-plan-scroll");
    assert!(
        viewport.size.height < rows + room * 2.,
        "{at}: the body's view, {viewport:?}, holds less than two rows with their ring's room"
    );
    let start = loaded
        .frames
        .iter()
        .position(|frame| frame.list.is_some())
        .expect("the plan is drawn");
    for (index, frame) in loaded.frames[start..].iter().enumerate() {
        let list = frame.list.expect("the sequence");
        assert!(
            frame.on_sequence,
            "{at}: frame {index}: the sequence holds focus"
        );
        assert_eq!(
            list.size.height, snapped,
            "{at}: frame {index} draws the sequence two rows tall, on whole device pixels"
        );
        assert!(
            (list.top() - room - frame.viewport.top()).abs() < px(0.01),
            "{at}: frame {index} reveals the sequence, {list:?}, by its top edge, its \
             ring's room below the body's top, {:?}",
            frame.viewport
        );
        let first = frame.first.expect("the first commit");
        assert!(
            lies_inside(first, px(0.), frame.viewport),
            "{at}: frame {index} draws the first commit, {first:?}, whole inside the \
             body, {:?}",
            frame.viewport
        );
    }
}

#[gpui_kit::test]
async fn a_resize_or_text_size_with_the_form_open_lays_out_the_final_sequence_at_once(
    cx: &mut TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let repo = published_repository(directory.path());
    let (_host, root, form, cx, _loaded) =
        loaded_from_form(cx, &repo, size(px(461.), px(490.)), 18, None, Press::Click).await;
    let at = "461 × 490 at 18 pt";
    let room = cx.read(appearance::button_ring_room);
    assert!(
        rendered(cx, "rebase-list-focus").size.height < SEQUENCE_HEIGHT,
        "{at}: the half tile's body holds less than the whole sequence"
    );

    frames(cx, &form);
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    let at = "grown to 1,480 × 973 at 18 pt";
    assert_eq!(
        rendered(cx, "rebase-list-focus").size.height,
        SEQUENCE_HEIGHT,
        "{at}: the form fits with the whole sequence"
    );
    assert_every_frame_final(&frames(cx, &form), SEQUENCE_HEIGHT, room, at);

    set_interface_text_size(cx, &root, 13);
    draw(cx);
    let at = "1,480 × 973 at 13 pt";
    assert_eq!(
        rendered(cx, "rebase-list-focus").size.height,
        SEQUENCE_HEIGHT,
        "{at}: the form fits with the whole sequence"
    );
    assert_every_frame_final(&frames(cx, &form), SEQUENCE_HEIGHT, room, at);
}

#[gpui_kit::test]
async fn reopening_after_a_resize_lays_out_and_reveals_the_final_sequence(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let repo = published_repository(directory.path());
    let (host, _root, form, cx, _loaded) =
        loaded_from_form(cx, &repo, size(px(461.), px(490.)), 18, None, Press::Click).await;
    let room = cx.read(appearance::button_ring_room);
    let half = rendered(cx, "rebase-list-focus").size.height;
    assert!(half < SEQUENCE_HEIGHT, "the half tile's body holds less");
    let reopen = |cx: &mut VisualTestContext, window: Size<Pixels>| {
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        cx.simulate_resize(window);
        draw(cx);
        frames(cx, &form);
        cx.update(|window, cx| open_rebase_dialog(&host, &repo, Some(&form), window, cx));
        draw(cx);
        assert_eq!(
            focused_stop(cx, &form),
            Some("rebase-list-focus"),
            "the form reopens on its sequence"
        );
        frames(cx, &form)
    };
    let grown = reopen(cx, size(px(1480.), px(973.)));
    assert_every_frame_final(&grown, SEQUENCE_HEIGHT, room, "reopened at 1,480 × 973");
    let shrunk = reopen(cx, size(px(461.), px(490.)));
    assert_every_frame_final(&shrunk, half, room, "reopened at 461 × 490");
    assert!(
        shrunk.iter().all(|frame| frame.offset < px(0.)),
        "the reopened half tile's body is scrolled to the sequence in every frame"
    );
}

#[gpui_kit::test]
async fn a_line_going_draws_the_whole_sequence_in_every_frame(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let repo = published_repository(directory.path());
    let (_host, _root, form, cx, _loaded) =
        loaded_from_form(cx, &repo, size(px(1480.), px(973.)), 13, None, Press::Click).await;
    let room = cx.read(appearance::button_ring_room);
    let base = form.read_with(cx, |form, _| form.base.clone());
    let loaded = cx.update(|_, cx| base.read(cx).value().to_string());
    assert_eq!(
        rendered(cx, "rebase-list-focus").size.height,
        SEQUENCE_HEIGHT,
        "the form fits with the whole sequence"
    );
    let seed = |cx: &mut VisualTestContext| {
        form.read_with(cx, |form, _| form.fit.sequence.set(px(150.)));
        frames(cx, &form);
    };

    cx.update(|_, cx| {
        form.update(cx, |form, cx| {
            form.error = Some("The plan could not be read.".into());
            cx.notify();
        })
    });
    draw(cx);
    seed(cx);
    cx.update(|_, cx| {
        form.update(cx, |form, cx| {
            form.error = None;
            cx.notify();
        })
    });
    draw(cx);
    assert_every_frame_final(
        &frames(cx, &form),
        SEQUENCE_HEIGHT,
        room,
        "the error line goes",
    );

    cx.update(|window, cx| base.update(cx, |input, cx| input.set_value("elsewhere", window, cx)));
    draw(cx);
    assert!(
        form.read_with(cx, |form, cx| form.notices(cx).1),
        "the base field says another revision"
    );
    seed(cx);
    cx.update(|window, cx| {
        base.update(cx, |input, cx| input.set_value(loaded.clone(), window, cx))
    });
    draw(cx);
    assert_every_frame_final(
        &frames(cx, &form),
        SEQUENCE_HEIGHT,
        room,
        "Base edited goes",
    );
}

#[gpui_kit::test]
async fn a_turn_reversed_within_a_frame_moves_the_sequence(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let repo = published_series(directory.path(), 12);
    let (_host, _root, form, cx, _loaded) =
        loaded_from_form(cx, &repo, size(px(461.), px(490.)), 18, None, Press::Click).await;
    let (list, body) = form.read_with(cx, |form, _| {
        (form.scroll.clone(), form.body.scroll().clone())
    });
    cx.update(|window, _| {
        list.scroll_to_item(11, ScrollStrategy::Bottom);
        window.refresh();
    });
    draw(cx);
    let reach = list
        .0
        .borrow()
        .last_item_size
        .map(|size| size.item.height - size.contents.height)
        .expect("the sequence is laid out");
    assert!(reach < px(0.), "the sequence is longer than its view");
    assert_eq!(list.0.borrow().base_handle.offset().y, reach);
    let before = body.offset().y;
    let end = -body.max_offset().y;
    let viewport = rendered(cx, "rebase-plan-scroll");
    let position = rendered(cx, "rebase-list-focus")
        .intersect(&viewport)
        .center();
    let step = px(60.);
    let turn = |dy: Pixels| {
        gpui_kit::PlatformInput::Scroll(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), dy)),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: Default::default(),
        })
    };
    cx.update(|window, cx| {
        window.dispatch_event(turn(-step), cx);
        window.dispatch_event(turn(step), cx);
    });
    draw(cx);
    assert_eq!(
        list.0.borrow().base_handle.offset().y,
        reach + step,
        "the turn back moves the sequence off its end"
    );
    assert_eq!(
        body.offset().y,
        (before - step).max(end),
        "only the turn down reaches the body"
    );
}

#[gpui_kit::test]
async fn a_wheel_over_a_long_sequence_scrolls_it_before_the_body_at_18_pt(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let repo = published_series(directory.path(), 12);
    let (_host, _root, form, cx, _loaded) =
        loaded_from_form(cx, &repo, size(px(461.), px(490.)), 18, None, Press::Click).await;
    let at = "461 × 490 at 18 pt, twelve commits";
    let (list, body) = form.read_with(cx, |form, _| {
        assert_eq!(form.steps.len(), 12, "{at}: the plan loaded");
        (form.scroll.clone(), form.body.scroll().clone())
    });
    let offsets =
        |_: &mut VisualTestContext| (list.0.borrow().base_handle.offset().y, body.offset().y);
    let reach = list
        .0
        .borrow()
        .last_item_size
        .map(|size| size.item.height - size.contents.height)
        .expect("the sequence is laid out");
    assert!(reach < px(0.), "{at}: the sequence is longer than its view");
    let end = -body.max_offset().y;
    let (top, shown) = offsets(cx);
    assert_eq!(top, px(0.), "{at}: Load commits shows the first commit");
    assert!(
        shown < px(0.) && shown > end,
        "{at}: the body, scrolled to the sequence at {shown:?}, can move both ways, to {end:?}"
    );
    let step = px(60.);

    let mut last = offsets(cx);
    let mut turns = 0;
    while last.0 > reach {
        wheel_over(cx, "rebase-list-focus", -step);
        let now = offsets(cx);
        assert_eq!(
            now,
            ((last.0 - step).max(reach), last.1),
            "{at}: a turn down over the sequence at {last:?} scrolls it alone"
        );
        last = now;
        turns += 1;
        assert!(turns < 20, "{at}: the sequence reaches its end");
    }
    assert!(turns > 1, "{at}: the sequence took several turns");
    wheel_over(cx, "rebase-list-focus", -step);
    let now = offsets(cx);
    assert_eq!(
        now,
        (reach, (last.1 - step).max(end)),
        "{at}: at its end, a turn down over the sequence scrolls the body"
    );
    assert!(now.1 < last.1, "{at}: the body moved");
    last = now;

    let mut turns = 0;
    while last.0 < px(0.) {
        wheel_over(cx, "rebase-list-focus", step);
        let now = offsets(cx);
        assert_eq!(
            now,
            ((last.0 + step).min(px(0.)), last.1),
            "{at}: a turn up over the sequence at {last:?} scrolls it alone"
        );
        last = now;
        turns += 1;
        assert!(turns < 20, "{at}: the sequence reaches its top");
    }
    wheel_over(cx, "rebase-list-focus", step);
    let now = offsets(cx);
    assert_eq!(
        now,
        (px(0.), (last.1 + step).min(px(0.))),
        "{at}: at its top, a turn up over the sequence scrolls the body"
    );
    assert!(now.1 > last.1, "{at}: the body moved");

    cx.update(|_, _| {
        list.scroll_to_item(11, ScrollStrategy::Bottom);
    });
    cx.update(|window, _| window.refresh());
    draw(cx);
    let (bottom, shown) = offsets(cx);
    assert_eq!(bottom, reach, "{at}: the sequence shows its last commit");
    wheel_over(cx, "rebase-list-focus", px(2000.));
    assert_eq!(
        offsets(cx),
        (px(0.), shown),
        "{at}: a long turn up over the sequence brings it to its top alone"
    );

    cx.update(|window, _| {
        body.set_offset(Point::default());
        window.refresh();
    });
    draw(cx);
    assert_eq!(offsets(cx), (px(0.), px(0.)), "{at}");
    wheel_over(cx, "rebase-base-explanation", -step);
    assert_eq!(
        offsets(cx),
        (px(0.), (-step).max(end)),
        "{at}: a turn down over the explanation scrolls the body alone"
    );
    wheel_over(cx, "rebase-base-explanation", step);
    assert_eq!(
        offsets(cx),
        (px(0.), px(0.)),
        "{at}: a turn up over the explanation scrolls the body alone"
    );
}

#[gpui_kit::test]
async fn a_turn_by_lines_or_sideways_over_a_long_sequence_chains_at_its_end(
    cx: &mut TestAppContext,
) {
    let directory = tempfile::tempdir().unwrap();
    let repo = published_series(directory.path(), 12);
    let (_host, _root, form, cx, _loaded) =
        loaded_from_form(cx, &repo, size(px(461.), px(490.)), 18, None, Press::Click).await;
    let at = "461 × 490 at 18 pt, twelve commits";
    let (list, body) = form.read_with(cx, |form, _| {
        assert_eq!(form.steps.len(), 12, "{at}: the plan loaded");
        (form.scroll.clone(), form.body.scroll().clone())
    });
    let offsets =
        |_: &mut VisualTestContext| (list.0.borrow().base_handle.offset().y, body.offset().y);
    let reach = list
        .0
        .borrow()
        .last_item_size
        .map(|size| size.item.height - size.contents.height)
        .expect("the sequence is laid out");
    let end = -body.max_offset().y;
    let sideways = || ScrollDelta::Pixels(point(px(-60.), px(0.)));

    let start = offsets(cx);
    assert_eq!(start.0, px(0.), "{at}: Load commits shows the first commit");
    turn_over(cx, "rebase-list-focus", sideways());
    assert_eq!(
        offsets(cx),
        (px(-60.), start.1),
        "{at}: a sideways turn over the sequence scrolls it alone"
    );

    list.scroll_to_item(11, ScrollStrategy::Bottom);
    cx.update(|window, _| window.refresh());
    draw(cx);
    let last = offsets(cx);
    assert_eq!(last.0, reach, "{at}: the sequence shows its last commit");
    turn_over(cx, "rebase-list-focus", sideways());
    let now = offsets(cx);
    assert_eq!(
        now,
        (reach, (last.1 - px(60.)).max(end)),
        "{at}: at its end, a sideways turn over the sequence scrolls the body"
    );
    assert!(now.1 < last.1, "{at}: the body moved");

    let last = now;
    turn_over(cx, "rebase-list-focus", ScrollDelta::Lines(point(0., -1.)));
    let now = offsets(cx);
    assert!(
        now.0 == reach && now.1 < last.1,
        "{at}: at its end, a turn by lines down over the sequence at {last:?} scrolls the \
         body alone, to {now:?}"
    );
    let last = now;
    turn_over(cx, "rebase-list-focus", ScrollDelta::Lines(point(0., 1.)));
    let now = offsets(cx);
    assert!(
        now.0 > reach && now.1 == last.1,
        "{at}: a turn by lines up over the sequence at {last:?} scrolls it alone, to {now:?}"
    );
}

#[gpui_kit::test]
async fn the_rebase_form_opens_with_its_first_stop_focused_and_ringed(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let repo = tagged_repository(directory.path());
    let (host, root, cx) = open_rebase_window(cx, &repo).await;
    cx.simulate_resize(size(px(1000.), px(680.)));
    draw(cx);
    let mut existing: Option<Entity<RebaseForm>> = None;
    let open = |cx: &mut VisualTestContext, existing: &mut Option<Entity<RebaseForm>>| {
        let form =
            cx.update(|window, cx| open_rebase_dialog(&host, &repo, existing.as_ref(), window, cx));
        *existing = Some(form.clone());
        draw(cx);
        form
    };
    let accent = cx.read(|cx| gpui_kit::Hsla::from(rgb(palette(cx).accent)));
    let sequence_ringed = |cx: &mut VisualTestContext| {
        let list = cx
            .debug_bounds("rebase-list-focus")
            .expect("the sequence is drawn");
        gitturtle_ui::test_support::painted_outlines(cx, accent)
            .into_iter()
            .find(|edge| {
                (edge.bounds.left() - list.left()).abs() <= px(1.)
                    && (edge.bounds.top() - list.top()).abs() <= px(1.)
                    && (edge.bounds.right() - list.right()).abs() <= px(1.)
                    && (edge.bounds.bottom() - list.bottom()).abs() <= px(1.)
            })
            .is_some_and(|edge| edge.width == px(1.) && edge.whole)
    };

    let form = open(cx, &mut existing);
    let (base, text) = cx.read(|cx| {
        let base = form.read(cx).base.read(cx);
        (base.focus_handle(cx), base.input_bounds())
    });
    assert!(
        cx.update(|window, _| base.is_focused(window)),
        "the base field holds focus as the form opens"
    );
    gitturtle_ui::focus_ring::assert_input_ringed(cx, text, "the rebase base field");
    assert_room_for_rings(
        cx,
        &host,
        &root,
        &["load-rebase-commits"],
        &["interactive-rebase-title", "dialog-dismiss: Close"],
    );

    cx.update(|window, cx| form.update(cx, |form, cx| form.load(window, cx)));
    host.drain_operations();
    draw(cx);
    let sequence = form.read_with(cx, |form, _| form.focus.clone());
    assert!(cx.update(|window, _| sequence.is_focused(window)));
    cx.simulate_keystrokes("down");
    draw(cx);
    assert!(sequence_ringed(cx), "a key rings the focused sequence");

    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(!cx.update(|window, _| sequence.is_focused(window)));
    open(cx, &mut existing);
    assert!(
        cx.update(|window, _| sequence.is_focused(window)),
        "the form reopens on the sequence it loaded"
    );
    assert!(sequence_ringed(cx), "the reopened sequence is ringed");
}

#[gpui_kit::test]
async fn return_in_base_field_loads_commits_instead_of_closing_dialog(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let repo = tagged_repository(directory.path());
    let (host, _root, cx) = open_rebase_window(cx, &repo).await;
    let form = cx.update(|window, cx| open_rebase_dialog(&host, &repo, None, window, cx));
    draw(cx);
    let base_focus = form.read_with(cx, |form, cx| form.base.read(cx).focus_handle(cx));
    cx.update(|window, cx| base_focus.focus(window, cx));
    draw(cx);
    cx.simulate_keystrokes("enter");
    host.drain_operations();
    draw(cx);
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "Return in the base field must keep Edit local commits… open"
    );
    form.read_with(cx, |form, _| {
        assert!(
            !form.closed && form.plan.is_some(),
            "Return in the base field must load the commit plan"
        );
    });
}
