use super::super::*;

pub(crate) fn draw(cx: &mut VisualTestContext) {
    crate::tags::settling::reset();
    crate::commit_message::State::forget_laid_out_toolbars();
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
        cx.executor().run_until_parked();
    }
}

/// Waits for the window's active repository-reader (`app.task`) and
/// working-tree status (`app.status_task`) reads to land and draws the settled
/// view.
///
/// Draining `app.worker` / `app.operations` directly before `run_until_parked`
/// follows the same contract as `Worker::wait_idle` and `SerialExecutor::drain`:
/// it waits on GitTurtle's OS worker threads while holding `TestClock` instead
/// of parking `TestScheduler` across real-time Git subprocess I/O (whose 15 s
/// parking guard also advances `TestClock` by wall-clock time).
pub(crate) async fn settle(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    for _ in 0..8 {
        cx.executor().run_until_parked();
        let (has_task, has_status) =
            app.read_with(cx, |app, _| (app.task.is_some(), app.status_task.is_some()));
        if !has_task && !has_status {
            break;
        }
        if has_task {
            app.read_with(cx, |app, _| app.worker.wait_idle());
        }
        if has_status {
            app.read_with(cx, |app, _| app.operations.drain());
        }
    }
    cx.executor().run_until_parked();
    let tasks = cx.update(|_, cx| {
        app.update(cx, |app, _| {
            [app.task.take(), app.status_task.take()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
        })
    });
    for task in tasks {
        task.await;
    }
    draw(cx);
}

/// Asserts what Changes says where the shown repository's working status
/// is not read and no read of it runs
/// (`GitTurtle::working_status_not_read`), as after a read that failed,
/// on the route `at`: the branch picker reads "Not read", says `failure`
/// and the way back in its tooltip and offers no menu, and the header
/// lays out the label it draws; the composer names no branch and draws
/// no staged count; Fetch, Pull and Push refuse, looking it, and say
/// why, as the palette's Branch does.
pub(crate) fn assert_claims_no_branch(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    failure: &str,
    at: &str,
) {
    use crate::branch_actions::{NOT_READ, PICKER_LABEL};
    use crate::workspace::{NOT_READ_REASON, refusals};
    let tooltip = |id: &str| CONTROL_TOOLTIPS.with(|tooltips| tooltips.borrow().get(id).cloned());
    assert_eq!(
        PICKER_LABEL.with(|label| label.borrow().clone()).as_deref(),
        Some(NOT_READ),
        "{at}: the picker"
    );
    let said = tooltip("current-branch").expect("the picker's tooltip");
    assert!(
        said.contains(failure) && said.ends_with(" · Refresh to read it again"),
        "{at}: the picker says the failure and the way back: {said}"
    );
    assert_eq!(
        refusals::get("current-branch").map(|r| (r.announced, r.dimmed)),
        Some((true, true)),
        "{at}: the picker offers no menu"
    );
    let (laid, drawn) = cx.update(|window, cx| {
        (
            app.read(cx).chrome_widths(window).branch,
            laid_out_text_width(
                shaped_width(
                    NOT_READ,
                    appearance::ui_text(12.),
                    FontWeight::MEDIUM,
                    window,
                ),
                window,
            ),
        )
    });
    assert_eq!(laid, drawn, "{at}: the header lays out the picker's label");
    assert_eq!(
        tooltip("commit-composer-heading").as_deref(),
        Some("Create a commit"),
        "{at}: the composer names no branch"
    );
    assert!(
        cx.debug_bounds("commit-composer-branch/Not read").is_some(),
        "{at}: the composer's branch line"
    );
    assert!(
        cx.debug_bounds("commit-staged-count").is_none(),
        "{at}: no staged count"
    );
    for id in ["fetch", "pull", "push"] {
        assert_eq!(
            refusals::get(id).map(|r| (r.announced, r.dimmed)),
            Some((true, true)),
            "{at}: {id} refuses"
        );
        let said = tooltip(id).unwrap_or_default();
        assert!(said.ends_with(NOT_READ_REASON), "{at}: {id} says {said}");
    }
    let branch = cx.update(|window, cx| {
        (app.read(cx)).menu_command_reason(crate::command_palette::CommandId::Branch, window, cx)
    });
    assert_eq!(branch, Some(NOT_READ_REASON), "{at}: the palette's Branch");
}

/// Holds quiet reads from starting for the rest of the test, once one
/// already running has landed, so state a test sets by hand where a
/// quiet read installs the repository's own, as the profile or the
/// working status, stays as set. [`settle`] lands the reads the window
/// awaits as tasks, but not the rescan the watcher's setup asks for as
/// it lands, nor the read a fixture's own writes ask for once their
/// events settle, and either lands at whatever park comes next: on a
/// macOS host one replaced a profile set to "Al" with the fixture's
/// identity, "Fixture", before the header drew it.
pub(crate) fn hold_quiet_reads_for_test(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    cx.update(|_, cx| app.update(cx, |app, _| app.automatic.hold_quiet_reads(true)));
    for _ in 0..8 {
        if !app.read_with(cx, |app, _| app.automatic.quiet_read_running()) {
            return;
        }
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
    }
    panic!("a running quiet read never landed");
}

/// Lands the recent-project saves asked for so far. Every snapshot that
/// lands remembers its repository on the preference thread
/// (`GitTurtle::remember_repository`), and the save's reply adds the
/// project to the window's list, which draws a frame, and gives the hub
/// the store's own list. [`settle`] cannot wait for that thread, so the
/// reply lands at whatever park follows the write. On a hosted Ubuntu
/// runner one landed after a test had set three recent projects and
/// before the frame it read the second row from, which drew the store's
/// one project. Landing in the park after a resize whose frames a test
/// counts, it draws that step's frame a second time.
///
/// [`styled_history_window`] lands the opening's own, so a test begins
/// with none in flight. A test that opens another repository, and then
/// sets the hub's recent list by hand, lands that opening's save here
/// first. One that then counts frames lands that opening's path filter
/// as well, whose reply draws a frame too: the filter's drain before
/// this call, as the opener does, or `land_every_reply`, which lands
/// every reply the window waits for.
pub(crate) fn land_recent_saves_for_test(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    app.read_with(cx, |app, _| app.preferences_writer.drain());
    cx.executor().run_until_parked();
}

/// A 1000 × 680 window on a one-commit fixture, in History with the
/// commit selected. Keep the returned directory until the test ends.
pub(crate) async fn history_window(
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, Entity<GitTurtle>, &mut VisualTestContext) {
    history_window_from(
        cx,
        "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 13\nfixture notes\nM 100644 inline notes.txt\ndata 6\nnotes\n\ndone\n",
    )
    .await
}

/// A `git fast-import` stream of `commits` commits on `main`, each
/// rewriting `notes.txt`; the newest writes `lines` numbered lines, so
/// its comparison has at least that many diff lines.
pub(crate) fn history_script(commits: usize, lines: usize) -> String {
    let mut input = String::new();
    for commit in 0..commits {
        let notes: String = if commit + 1 == commits {
            (1..=lines).map(|line| format!("note {line}\n")).collect()
        } else {
            format!("draft {commit}\n")
        };
        let message = format!("fixture notes {commit}");
        input.push_str(&format!(
            "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata {}\n{message}\nM 100644 inline notes.txt\ndata {}\n{notes}\n",
            1_700_000_000 + commit,
            message.len(),
            notes.len(),
        ));
    }
    input + "done\n"
}

/// A Git LFS pointer to `body`.
pub(super) fn lfs_pointer(body: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
        gitturtle_core::lower_hex(Sha256::digest(body)),
        body.len()
    )
}

/// The `(path, bytes)` files a fixture commit writes.
pub(super) type Files<'a> = &'a [(&'a str, &'a [u8])];

/// A `git fast-import` stream of one commit per `(message, files)` on
/// `main`, oldest first, each writing its files.
pub(super) fn file_commits(commits: &[(&str, Files<'_>)]) -> Vec<u8> {
    let mut input = Vec::new();
    for (index, (message, files)) in commits.iter().enumerate() {
        input.extend_from_slice(
            format!(
                "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata {}\n{message}\n",
                1_700_000_000 + index,
                message.len(),
            )
            .as_bytes(),
        );
        for (path, bytes) in *files {
            input.extend_from_slice(
                format!("M 100644 inline {path}\ndata {}\n", bytes.len()).as_bytes(),
            );
            input.extend_from_slice(bytes);
            input.push(b'\n');
        }
    }
    input.extend_from_slice(b"done\n");
    input
}

/// Whether `control`, with the focus ring it draws outside its edge,
/// lies inside `area`.
#[cfg(target_os = "linux")]
pub(super) fn holds_with_ring(area: Bounds<Pixels>, control: Bounds<Pixels>) -> bool {
    let ring = appearance::BUTTON_FOCUS_RING.width + appearance::BUTTON_FOCUS_RING.gap;
    let slack = px(0.5);
    control.left() - ring >= area.left() - slack
        && control.right() + ring <= area.right() + slack
        && control.top() - ring >= area.top() - slack
        && control.bottom() + ring <= area.bottom() + slack
}

/// At 13 and 18 pt in 461 × 490, 461 × 980, 640 × 680 and 1,480 × 980
/// windows, the open controls of the sides `offered` (each side's caption
/// named `names`) share one top and one width, on their names' line
/// where the narrower drawn caption, whether or not its side offers one,
/// holds the scaled 28 px icon beside its name, and otherwise in the
/// toolbar's row, above the
/// captions, where every drawn side's name and dimensions stay level with
/// the other's. Whether the walk met controls on the names' line, in the
/// toolbar, and both sides' dimensions drawn beneath the names with the
/// controls in the toolbar.
#[cfg(target_os = "linux")]
pub(super) fn caption_controls_take_one_place(
    cx: &mut VisualTestContext,
    what: &str,
    offered: &[usize],
    names: [&str; 2],
) -> (bool, bool, bool) {
    let bounds = |selector: String, cx: &mut VisualTestContext| {
        let selector: &'static str = selector.leak();
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    };
    let slack = px(0.5);
    let (mut inline_met, mut toolbar_met, mut level_met) = (false, false, false);
    for (text, width, height) in [
        (13, 461., 490.),
        (18, 461., 490.),
        (13, 461., 980.),
        (18, 461., 980.),
        (13, 640., 680.),
        (18, 640., 680.),
        (13, 1480., 980.),
        (18, 1480., 980.),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let at = format!("{what} at {text} pt in {width} × {height}");
        let drawn: Vec<usize> = [0, 1]
            .into_iter()
            .filter(|index| {
                cx.debug_bounds(format!("image-side-caption-{index}").leak())
                    .is_some()
            })
            .collect();
        for &index in &drawn {
            assert_eq!(
                cx.debug_bounds(format!("image-system-preview-{index}").leak())
                    .is_some(),
                offered.contains(&index),
                "{at}: side {index} offers its control only where it is offered"
            );
        }
        let controls: Vec<_> = offered
            .iter()
            .map(|index| bounds(format!("image-system-preview-{index}"), cx))
            .collect();
        assert!(
            controls.iter().all(|control| {
                (control.top() - controls[0].top()).abs() <= slack
                    && (control.size.width - controls[0].size.width).abs() <= slack
            }),
            "{at}: the controls take one place and one form: {controls:?}"
        );
        let captions: Vec<_> = [0, 1]
            .map(|index| cx.debug_bounds(format!("image-side-caption-{index}").leak()))
            .to_vec();
        // Chosen from every drawn caption, whether or not its side
        // offers a control, so one side's control stands where both do.
        let fits = cx.update(|window, _| {
            drawn
                .iter()
                .map(|&index| {
                    let caption = captions[index].expect("a drawn side's caption");
                    crate::image_compare::caption_room(
                        index,
                        caption.size.width,
                        names[index],
                        window,
                    )
                })
                .fold(px(f32::MAX), Pixels::min)
                >= appearance::ui_size(28.)
        });
        for (&index, control) in offered.iter().zip(&controls) {
            let name = bounds(format!("image-side-name-{index}"), cx);
            if fits {
                assert!(
                    (control.top() - name.top()).abs() <= slack
                        && control.left() >= name.right() - slack,
                    "{at}: where the narrower caption holds the icon beside its name, control {index} {control:?} stays on its name's line {name:?}"
                );
            } else {
                let toolbar = bounds("image-toolbar".into(), cx);
                assert!(
                    holds_with_ring(toolbar, *control) && control.bottom() <= name.top(),
                    "{at}: where the narrower caption cannot hold it, control {index} {control:?} stands in the toolbar {toolbar:?}, above its name {name:?}"
                );
            }
        }
        if drawn.len() == 2 {
            let names = [0, 1].map(|index| bounds(format!("image-side-name-{index}"), cx));
            assert!(
                (names[0].top() - names[1].top()).abs() <= slack,
                "{at}: both names stay level: {names:?}"
            );
            let details =
                [0, 1].map(|index| cx.debug_bounds(format!("image-side-details-{index}").leak()));
            if let [Some(before), Some(after)] = details {
                assert!(
                    (before.top() - after.top()).abs() <= slack,
                    "{at}: both sides' dimensions stay level: {before:?} and {after:?}"
                );
                level_met |= !fits;
            }
        }
        inline_met |= fits;
        toolbar_met |= !fits;
    }
    (inline_met, toolbar_met, level_met)
}

/// After a click on After's Open in default app that opens nothing, with
/// `failure`, at `text` pt in a `width` × `height` window: After's caption,
/// the band's half, its line, the image and the line's height, the
/// lines it shows and the room beneath the captions.
#[cfg(target_os = "linux")]
pub(super) fn refused(
    cx: &mut VisualTestContext,
    failure: crate::system_preview::NotOpened,
    (text, width, height): (u8, f32, f32),
) -> RefusedBand {
    use crate::system_preview::tests::queue;
    let bounds = |selector: &'static str, cx: &mut VisualTestContext| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn at {text} pt in {width} × {height}"))
    };
    cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
    cx.simulate_resize(size(px(width), px(height)));
    draw(cx);
    queue(Err(failure));
    let control = bounds("image-system-preview-1", cx);
    cx.simulate_click(control.center(), Modifiers::default());
    cx.run_until_parked();
    draw(cx);
    // Each line as the text element lays it out, at a device pixel.
    let line_height =
        cx.update(|window, _| crate::image_compare::text_line(appearance::ui_text(11.), window));
    let line = bounds("image-system-preview-1/note", cx);
    RefusedBand {
        caption: bounds("image-side-caption-1", cx),
        band: bounds("image-side-note-1", cx),
        line,
        image: cx.debug_bounds("image-canvas-area"),
        room: bounds("image-stage-room", cx),
        line_height,
        lines: line.size.height / line_height,
    }
}

#[cfg(target_os = "linux")]
pub(super) struct RefusedBand {
    pub(super) caption: Bounds<Pixels>,
    pub(super) band: Bounds<Pixels>,
    pub(super) line: Bounds<Pixels>,
    pub(super) image: Option<Bounds<Pixels>>,
    pub(super) room: Bounds<Pixels>,
    pub(super) line_height: Pixels,
    pub(super) lines: f32,
}

/// Rebuilds the image comparison's sides with `edit`'s changes, as a
/// worker's answer carrying them would arrive.
pub(crate) fn edit_image_sides(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    edit: impl Fn(usize, &mut crate::worker::ImageSide),
) {
    app.update(cx, |app, cx| {
        let Some(Content::Images { old, new }) = app.content.as_deref() else {
            panic!("an image comparison is shown");
        };
        let mut sides = [old, new].map(|side| crate::worker::ImageSide {
            animation: side.animation.clone(),
            captured: side.captured.clone(),
            system_preview: side.system_preview,
            literal_source: side.literal_source.clone(),
            image: side.image.clone(),
            render: side.render.clone(),
            message: side.message.clone(),
            bytes: side.bytes,
            lfs_pointer: side.lfs_pointer.clone(),
        });
        for (index, side) in sides.iter_mut().enumerate() {
            edit(index, side);
        }
        app.images = sides.each_ref().map(|side| side.render.clone());
        let [old, new] = sides;
        app.content = Some(Arc::new(Content::Images {
            old: Box::new(old),
            new: Box::new(new),
        }));
        cx.notify();
    });
}

/// Shows the first tracked file `query` finds as a source, as Quick Open
/// does, once its read lands.
#[cfg(target_os = "linux")]
pub(crate) async fn show_source(app: &Entity<GitTurtle>, cx: &mut VisualTestContext, query: &str) {
    use gitturtle_core::{HistoryCancellation, PathScope};
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let repo = app.repository.clone().expect("a repository");
            let paths = repo
                .search_tracked_paths(
                    &PathScope::Revision("HEAD".into()),
                    query,
                    &HistoryCancellation::default(),
                )
                .expect("tracked paths");
            let entry = paths.entries.first().expect("the file").clone();
            app.show_tracked_file(paths.scope, entry, window, cx);
        })
    });
    settle(app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.is_quick_source()),
        "a source is shown"
    );
}

/// Whether hovering `selector` shows a tooltip; the pointer then leaves.
#[cfg(target_os = "linux")]
pub(crate) fn shows_tooltip(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    let popover =
        cx.read(|cx| Background::from(gpui_kit::component::Theme::global(cx).tokens.popover));
    let popups = move |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == popover)
                .count()
        })
    };
    let control = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"));
    let before = popups(cx);
    cx.simulate_mouse_move(control.center(), None, Modifiers::default());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    draw(cx);
    let shown = popups(cx) > before;
    cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    draw(cx);
    shown
}

/// Every frame lays out `region` as the frame it settles in
/// ([`regions_match_their_settled_frames`]); its settled frame.
pub(super) fn frames_match_their_settled_frame(
    cx: &mut VisualTestContext,
    at: &str,
    region: &str,
    from: Option<&str>,
    step: impl FnOnce(&mut VisualTestContext),
) -> crate::in_frame::probe::Frame {
    regions_match_their_settled_frames(cx, at, &[region], from, step).remove(0)
}

/// Every frame lays out each of `regions` as the frame it settles in:
/// the frames `step` draws, as the probe recorded them
/// ([`crate::in_frame::probe`]), all equal the last of two more draws.
/// Frames before `from`, a part that marks when what `step` brings is
/// first drawn, are left out. Their settled frames, in the order named.
pub(super) fn regions_match_their_settled_frames(
    cx: &mut VisualTestContext,
    at: &str,
    regions: &[&str],
    from: Option<&str>,
    step: impl FnOnce(&mut VisualTestContext),
) -> Vec<crate::in_frame::probe::Frame> {
    use crate::in_frame::probe;
    probe::take();
    step(cx);
    let frames = probe::take();
    draw(cx);
    let last = probe::take();
    regions
        .iter()
        .map(|region| {
            let settled = last
                .iter()
                .rfind(|frame| frame.region == *region)
                .unwrap_or_else(|| panic!("{at}: {region} is drawn"));
            let drawn: Vec<_> = frames
                .iter()
                .filter(|frame| frame.region == *region)
                .skip_while(|frame| from.is_some_and(|part| frame.part(part).is_none()))
                .collect();
            assert!(!drawn.is_empty(), "{at}: {region} was drawn after the step");
            for (index, frame) in drawn.iter().enumerate() {
                assert_eq!(
                    *frame,
                    settled,
                    "{at}: frame {index} of {} lays {region} out as it settles",
                    drawn.len()
                );
            }
            settled.clone()
        })
        .collect()
}

/// What a width step is checked against, as its frame left it: History's
/// columns and the width it took, where the regions History and Compare
/// lay out are drawn, and the placeholder the changed files' filter and,
/// in History, the search field show and the one each reports to
/// assistive technology.
pub(super) type StepLayout = (
    Option<(f32, Vec<(Pixels, Pixels)>)>,
    Vec<(&'static str, Option<Bounds<Pixels>>)>,
    Vec<(SharedString, Option<String>)>,
);

/// The placeholder each of `fields` reports to assistive technology, as
/// its editing element writes it from the accessible metadata the field
/// was given as the last frame built it. The elements are built in one
/// test frame of their own, which then draws the window again, so each
/// field is read from the frame being checked: read one at a time, the
/// window drawn after the first refreshed what the second reported.
pub(super) fn accessible_placeholders(
    fields: &[Entity<InputState>],
    cx: &mut VisualTestContext,
) -> Vec<Option<String>> {
    let written = std::rc::Rc::new(RefCell::new(Vec::new()));
    let (placeholders, fields) = (written.clone(), fields.to_vec());
    cx.draw(
        point(px(0.), px(0.)),
        size(px(1.), px(1.)),
        move |window, cx| {
            for field in &fields {
                let placeholder = field.update(cx, |state, cx| {
                    let element = Render::render(state, window, cx).into_element();
                    let mut node = gpui::accesskit::Node::new(
                        element
                            .a11y_role()
                            .expect("the editing focus owner has a role"),
                    );
                    element.write_a11y_info(&mut node);
                    node.placeholder().map(str::to_owned)
                });
                placeholders.borrow_mut().push(placeholder);
            }
            div()
        },
    );
    written.take()
}

/// The layout [`StepLayout`] reads, as the last frame drew it.
pub(super) fn step_layout(
    app: &Entity<GitTurtle>,
    history: bool,
    cx: &mut VisualTestContext,
) -> StepLayout {
    const REGIONS: [&str; 13] = [
        "history-sidebar",
        "history-scope-toolbar",
        "history-scope-label",
        "history-pane",
        "commit-inspector",
        "changed-files-header",
        "selected-changed-file",
        "compare-toolbar",
        "preview-file-path",
        "preview-content",
        "compare-footer",
        "compare-footer-text",
        "text-review-menu",
    ];
    let columns = history.then(|| history_columns(app, cx));
    let regions = REGIONS
        .into_iter()
        .map(|region| (region, cx.debug_bounds(region)))
        .collect();
    let (filter, search) =
        app.read_with(cx, |app, _| (app.file_filter.clone(), app.search.clone()));
    let fields: Vec<_> = std::iter::once(filter)
        .chain(history.then_some(search))
        .collect();
    // Every field's drawn placeholder, then every field's accessible
    // one, before anything draws the window again.
    let drawn: Vec<SharedString> = fields
        .iter()
        .map(|field| field.read_with(cx, |field, _| field.presentation().placeholder().clone()))
        .collect();
    let fields = drawn
        .into_iter()
        .zip(accessible_placeholders(&fields, cx))
        .collect();
    (columns, regions, fields)
}

/// Answers and handles every read the window has asked for, and holds
/// its reader until the guard drops, so a test can count the frames an
/// interaction draws with no answer to a read landing among them. The
/// reader answers on its own thread, which `run_until_parked` does not
/// wait for: a read made before a width step once answered during it.
/// A window still asking for reads after eight passes fails the test
/// here, where it once went on with a read in flight.
pub(super) async fn quiet_reader(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
) -> crate::worker::ReaderHeld {
    const PASSES: usize = 8;
    for _ in 0..PASSES {
        let asked = app.read_with(cx, |app, _| {
            app.worker.wait_idle();
            app.worker.submissions()
        });
        settle(app, cx).await;
        draw(cx);
        if app.read_with(cx, |app, _| app.worker.submissions()) == asked {
            return app.read_with(cx, |app, _| app.worker.hold());
        }
    }
    panic!("the window still asks for reads after {PASSES} passes");
}

/// Steps a window from `from` to `to` at 13 and 18 pt, in History or,
/// given `path`, comparing that file of [`file_commits`]' image, text and
/// forty more files, with the inspector at its 320 px default where the
/// window holds it, and checks that the step draws one frame, the one it
/// settles in: one frame lays the repository's columns out, the next
/// frame's callbacks draw nothing, and that frame drew History's columns,
/// the regions beside them and the fields' placeholders where a window
/// opened at this width with these panels draws them, which nothing it
/// took from the earlier width reaches. Each source that drew such steps
/// twice on Wayland (`docs/benchmarks/2026-10-29-columns-in-frame.md`)
/// is checked: a field's placeholder fitted once the field was painted
/// and drawn by a refresh, as the changed files' filter's between 461 and
/// 980 px at 18 pt;
/// History's navigation group, drawn again where a window widens past
/// History's rail, notifying the window after the frame that fitted it;
/// and History's width, measured as History was prepainted, which asked
/// for the next frame to lay its columns out, and its list's probe
/// revealing the selected commit as it was painted, which asked for
/// another.
pub(super) async fn assert_a_width_step_draws_one_frame(
    cx: &mut TestAppContext,
    path: Option<&'static str>,
    from: Size<Pixels>,
    to: Size<Pixels>,
) {
    use crate::in_frame::probe;
    use crate::system_preview::tests::png;
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let paths: Vec<String> = (0..40).map(|index| format!("f-{index:02}.txt")).collect();
    let mut added: Vec<(&str, &[u8])> = vec![("image.png", &before), ("notes.txt", b"one\ntwo\n")];
    added.extend(paths.iter().map(|path| (path.as_str(), &b"first\n"[..])));
    let mut changed: Vec<(&str, &[u8])> =
        vec![("image.png", &after), ("notes.txt", b"one\nthree\n")];
    changed.extend(paths.iter().map(|path| (path.as_str(), &b"second\n"[..])));
    let input = file_commits(&[("add", added.as_slice()), ("change", changed.as_slice())]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    // The frames that lay the repository page's columns out, one each.
    let frames = || {
        probe::take()
            .iter()
            .filter(|frame| frame.region == "repository-columns")
            .count()
    };
    probe::watch();
    for text in [13, 18] {
        let at = format!(
            "{} at {text} pt, from {} × {} to {} × {}",
            path.unwrap_or("History"),
            from.width,
            from.height,
            to.width,
            to.height
        );
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(from);
        draw(cx);
        if let Some(path) = path {
            let index = app.read_with(cx, |app, _| {
                app.files
                    .iter()
                    .position(|file| file.new_path.as_deref() == Some(std::path::Path::new(path)))
                    .expect("the file changed")
            });
            cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(index, window, cx)));
        }
        settle(&app, cx).await;
        let panels = app.read_with(cx, |app, _| app.content_panels.clone());
        cx.update(|window, cx| {
            panels.update(cx, |panels, cx| {
                panels.resize_panel(1, px(320.), window, cx)
            })
        });
        draw(cx);
        let held = quiet_reader(&app, cx).await;
        frames();
        // The step's frames as the window asks for them: the resize and
        // every frame its update and the foreground tasks it leaves draw,
        // then the frame callbacks it left, with what they draw. The
        // reader is held, so no answer to a read lands among them: an
        // answer draws the content it brings, not the step.
        cx.simulate_resize(to);
        cx.run_until_parked();
        assert_eq!(frames(), 1, "{at}: the step draws one frame");
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        cx.run_until_parked();
        assert_eq!(frames(), 0, "{at}: the step asks for no further frame");
        let step = step_layout(&app, path.is_none(), cx);
        drop(held);
        // As a window opened at this width with these panels: History's
        // width, the lists' layouts and the placeholders as a new window
        // starts them, then every frame it asks for.
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.history_width = 900.;
                app.history_list_layout = None;
                app.file_list_layout = None;
                for field in [app.search.clone(), app.file_filter.clone()] {
                    field.update(cx, |field, cx| field.set_placeholder("", window, cx));
                }
                cx.notify();
            })
        });
        draw(cx);
        assert_eq!(
            step_layout(&app, path.is_none(), cx),
            step,
            "{at}: the step's frame is the one a window opened at this width draws"
        );
    }
    probe::stop();
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Lands every reply the window waits for, its reads, saves, watcher
/// setup and path filtering, and each that they ask for in turn, drawing
/// no frame of its own: the frames counted meanwhile are the ones the
/// replies draw. Each executor answers on a thread of its own, which
/// `run_until_parked` cannot wait for, so each is waited for in turn,
/// holding the test clock.
pub(super) fn land_every_reply(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    for _ in 0..16 {
        let asked = app.update(cx, |app, _| {
            app.worker.wait_idle();
            app.operations.drain();
            app.preferences_writer.drain();
            app.file_paths.drain();
            app.worker.submissions()
        });
        cx.run_until_parked();
        if app.read_with(cx, |app, _| {
            app.worker.submissions() == asked
                && app.automatic.replies_landed()
                && !app.working_paths.pending
                && !app.file_paths.pending
        }) {
            return;
        }
    }
    panic!("the window's replies kept asking for more");
}

/// A merge paused before its commit, with nothing left to resolve, in
/// `app`'s repository, read into its banner.
pub(super) async fn pause_a_merge(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let identity = [
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
    ];
    fixture_git(&repository, &["checkout", "-q", "-b", "side"]);
    std::fs::write(repository.join("side.txt"), "side\n").unwrap();
    fixture_git(&repository, &["add", "side.txt"]);
    fixture_git(
        &repository,
        &[&identity[..], &["commit", "-q", "-m", "side"]].concat(),
    );
    fixture_git(&repository, &["checkout", "-q", "main"]);
    fixture_git(
        &repository,
        &[
            &identity[..],
            &["merge", "-q", "--no-commit", "--no-ff", "side"],
        ]
        .concat(),
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    settle(app, cx).await;
}

/// A test's value for one of the layout's test seams, [`BODY_INSET`] or
/// [`TEST_FRAME`], for as long as it lives, and the seam's default once
/// it is dropped, as a failing test unwinds too, so no seam outlives its
/// test.
pub(super) struct Seam<T: Copy + Default + 'static>(
    &'static std::thread::LocalKey<std::cell::Cell<T>>,
);

impl<T: Copy + Default + 'static> Seam<T> {
    pub(super) fn new(seam: &'static std::thread::LocalKey<std::cell::Cell<T>>, value: T) -> Self {
        seam.with(|cell| cell.set(value));
        Self(seam)
    }
}

impl<T: Copy + Default + 'static> Drop for Seam<T> {
    fn drop(&mut self) {
        self.0.with(|cell| cell.set(T::default()));
    }
}

/// [`history_window`] on the repository `input` imports.
pub(crate) async fn history_window_from(
    cx: &mut TestAppContext,
    input: impl AsRef<[u8]>,
) -> (tempfile::TempDir, Entity<GitTurtle>, &mut VisualTestContext) {
    styled_history_window(cx, input.as_ref(), |root| root).await
}

/// Readies a test to build `GitTurtle`: from empty settings stores, then
/// with the kit and the renderer's image lifetime installed. Every test
/// that builds the app starts here, before it writes any store of its
/// own. A `#[gpui::test]` runs every seed on one thread, which keeps one
/// test settings directory, so without the reset a seed's app read what
/// the last seed saved: its recent projects, its GitHub reply drafts, the
/// preference file a later seed expected to create.
pub(crate) fn init_app(cx: &mut TestAppContext) {
    preferences::fresh_test_settings_directory();
    cx.update(|cx| {
        gpui_kit::init(cx);
        image_lifetime::init(cx);
        native_accessibility::set_overlay_room(cx);
    });
}

/// [`history_window_from`] on the repository the `input` bytes import,
/// with the window's root styled by `style`, as the width walk marks
/// every text run (`width_walk`).
pub(crate) async fn styled_history_window<'a>(
    cx: &'a mut TestAppContext,
    input: &[u8],
    style: impl FnOnce(gpui_kit::component::Root) -> gpui_kit::component::Root + 'static,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    &'a mut VisualTestContext,
) {
    styled_history_window_populated(cx, input, &[], &[], style).await
}

pub(super) async fn styled_history_window_populated<'a>(
    cx: &'a mut TestAppContext,
    input: &[u8],
    staged: &[(&str, &[u8])],
    unstaged: &[(&str, &[u8])],
    style: impl FnOnce(gpui_kit::component::Root) -> gpui_kit::component::Root + 'static,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    &'a mut VisualTestContext,
) {
    use gpui_kit::component::Root;
    use std::{cell::RefCell, rc::Rc};

    cx.executor().allow_parking();
    init_app(cx);
    let fixture = tempfile::tempdir().unwrap();
    let initial = fixture.path().join("narrow");
    crate::test_support::git_fixture::import_fast_import_repo(&initial, input).unwrap();
    if !staged.is_empty() || !unstaged.is_empty() {
        crate::test_support::git_fixture::populate_working_tree(&initial, staged, unstaged)
            .unwrap();
    }
    let initial = initial.canonicalize().unwrap_or(initial);
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let observed = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            GitTurtle::new(
                Some(initial),
                Preferences::default(),
                repository_tabs::Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            )
        });
        *captured.borrow_mut() = Some(app.clone());
        style(Root::new(app, window, cx))
    });
    let app = observed.borrow_mut().take().unwrap();
    cx.simulate_resize(size(px(1000.), px(680.)));
    settle(&app, cx).await;
    // The opening asks two threads that `settle` cannot wait for, and
    // each reply draws a frame as it lands: the snapshot's
    // recent-project save, on the preference thread, and the working
    // rows' path filter, which the status read asks for as it lands, on
    // the filter's lane. Both land here, so no test begins with either
    // in flight: landing in the park after a resize, either draws that
    // step's frame a second time, and a hosted Ubuntu runner drew two
    // in the first step
    // `a_compare_width_step_draws_one_frame_where_it_settles` counts.
    app.read_with(cx, |app, _| app.file_paths.drain());
    land_recent_saves_for_test(&app, cx);
    assert_eq!(
        app.read_with(cx, |app, _| app
            .profile
            .as_ref()
            .map(|profile| (profile.name.clone(), profile.email.clone()))),
        Some(("Fixture".to_owned(), "fixture@example.invalid".to_owned())),
        "the app reads the fixture's own identity, never the caller's"
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(0, window, cx)));
    settle(&app, cx).await;
    (fixture, app, cx)
}

/// Whether `inner` lies inside `outer`, edges included.
pub(super) fn within(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
    inner.left() >= outer.left()
        && inner.right() <= outer.right()
        && inner.top() >= outer.top()
        && inner.bottom() <= outer.bottom()
}

/// A `git fast-import` stream of two commits on `main`: the older adds
/// `older` files and the newer `newer` more.
pub(super) fn files_script(older: usize, newer: usize) -> String {
    let mut input = String::new();
    for (commit, (first, files)) in [(0, older), (older, newer)].into_iter().enumerate() {
        let message = format!("fixture files {commit}");
        input.push_str(&format!(
            "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata {}\n{message}\n",
            1_700_000_000 + commit,
            message.len(),
        ));
        for file in first..first + files {
            input.push_str(&format!("M 100644 inline file-{file:02}.txt\ndata 2\nx\n"));
        }
        input.push('\n');
    }
    input + "done\n"
}

/// Visible diff lines: the patch editor's text within the preview's
/// content area and the window.
pub(super) fn visible_diff_lines(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    height: f32,
) -> f32 {
    let content = cx.debug_bounds("preview-content").unwrap();
    let (line, text) = cx.update(|_, cx| {
        let editor = app.read(cx).patch_editor.clone().expect("a unified diff");
        let state = editor.read(cx);
        (state.line_height().unwrap(), state.text_bounds().unwrap())
    });
    let bottom = text.bottom().min(content.bottom()).min(px(height));
    ((bottom - text.top().max(content.top())) / line)
        .floor()
        .max(0.)
}

/// A local bare `origin` that `main` tracks one commit behind, read again
/// by Refresh, so Fetch, Pull and Push are enabled and the action bar
/// shows the ahead and behind counts. Nothing is fetched or pushed.
pub(super) async fn track_a_local_origin(
    fixture: &std::path::Path,
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
) {
    let repository = fixture.join("narrow");
    let bare = fixture.join("origin.git");
    fixture_git(
        fixture,
        &["init", "--quiet", "--bare", bare.to_str().unwrap()],
    );
    fixture_git(
        &repository,
        &["remote", "add", "origin", bare.to_str().unwrap()],
    );
    fixture_git(
        &repository,
        &["update-ref", "refs/remotes/origin/main", "main~1"],
    );
    fixture_git(
        &repository,
        &["branch", "--quiet", "--set-upstream-to=origin/main", "main"],
    );
    press_refresh(app, cx).await;
}

/// The full chrome `GitTurtle::chrome` predicts, and the chrome drawn.
pub(super) fn predicted_chrome(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
) -> ((Pixels, Pixels), Chrome) {
    cx.update(|window, cx| {
        let app = app.read(cx);
        let widths = app.chrome_widths(window);
        (
            app.full_chrome_heights(&widths, window, cx),
            app.chrome(window, cx),
        )
    })
}

/// The chrome controls `ringed` looks for, in their Tab order.
pub(super) const CHROME_CONTROLS: [&str; 11] = [
    "page-back",
    "history-tab",
    "changes-tab",
    "pull-requests",
    "profile-button",
    "settings",
    "current-branch",
    "fetch",
    "pull",
    "push",
    "git-actions-toggle",
];

/// The control among `CHROME_CONTROLS` whose focus ring is painted: the
/// quad the installed ring's room outside its bounds.
pub(super) fn ringed(cx: &mut VisualTestContext) -> Option<&'static str> {
    let room = cx.read(appearance::button_ring_room);
    let quads = cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.border_widths.top.0 > 0.)
            .map(|quad| {
                let (origin, extent) = (quad.bounds.origin, quad.bounds.size);
                let logical = |value: ScaledPixels| px(value.as_f32() / scale);
                Bounds::new(
                    point(logical(origin.x), logical(origin.y)),
                    size(logical(extent.width), logical(extent.height)),
                )
            })
            .collect::<Vec<_>>()
    });
    CHROME_CONTROLS.into_iter().find(|selector| {
        cx.debug_bounds(selector).is_some_and(|control| {
            let ring = control.dilate(room);
            quads.iter().any(|quad| {
                (quad.left() - ring.left()).abs() < px(0.5)
                    && (quad.right() - ring.right()).abs() < px(0.5)
                    && (quad.top() - ring.top()).abs() < px(0.5)
                    && (quad.bottom() - ring.bottom()).abs() < px(0.5)
            })
        })
    })
}

/// Starts a Stage all and holds it, as a slow write: its label is set at
/// once and its busy look waits for `workspace::BUSY_LOOK_DELAY`. The
/// write runs once the returned guard drops.
pub(super) fn hold_stage_all(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
) -> crate::operations::Held {
    let held = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.write(
                gitturtle_core::WriteCommand::StageAll,
                "Working…",
                window,
                cx,
            )
        })
    });
    draw(cx);
    held
}

/// A 40-commit History in Working Changes with two staged new files and
/// one modified file, as the native review's fixture has.
pub(super) async fn working_window(
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, Entity<GitTurtle>, &mut VisualTestContext) {
    let (fixture, app, cx) = styled_history_window_populated(
        cx,
        history_script(40, 3).as_bytes(),
        &[("alpha.txt", b"alpha\n"), ("beta.txt", b"beta\n")],
        &[("notes.txt", b"edited\n")],
        std::convert::identity,
    )
    .await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    // The counts are the rows', prepared on the path filter's thread,
    // which `settle` does not wait for: a loaded host once read the
    // rows of the status before, one staged file, beside the new one.
    crate::path_filter::filters_land(&app, cx);
    assert_eq!(
        app.read_with(cx, |app, _| (
            app.working_paths.staged_count,
            app.work_status.as_ref().map(|status| status.entries.len())
        )),
        (2, Some(3))
    );
    (fixture, app, cx)
}

/// The accessibility node `field`'s editing element writes, built inside
/// a draw. Outside one, GPUI allocates the elements a render makes in a
/// thread-wide arena that nothing clears, so they held the field after
/// the test's app was gone, which GPUI's leak check reports when the
/// app drops; a draw allocates them in the app's own arena and clears
/// it. The draw paints nothing.
pub(crate) fn input_node<S: Render>(
    cx: &mut VisualTestContext,
    field: &Entity<S>,
) -> gpui::accesskit::Node {
    use gpui::Element as _;
    let mut written = None;
    let viewport = cx.update(|window, _| window.viewport_size());
    cx.draw(point(px(0.), px(0.)), viewport, |window, cx| {
        field.update(cx, |state, cx| {
            let element = Render::render(state, window, cx).into_element();
            let mut node = gpui::accesskit::Node::new(element.a11y_role().unwrap());
            element.write_a11y_info(&mut node);
            written = Some(node);
        });
        div()
    });
    written.expect("the field's element was built")
}

/// The accessibility node `build` writes, built inside the render of a
/// view drawn for it: a kit control's render asks for the view it is
/// drawn in, which a bare draw has none of.
pub(crate) fn view_node(
    cx: &mut VisualTestContext,
    build: impl Fn(&mut Window, &mut App) -> gpui::accesskit::Node + 'static,
) -> gpui::accesskit::Node {
    struct Probe<F> {
        build: F,
        node: Option<gpui::accesskit::Node>,
    }
    impl<F: Fn(&mut Window, &mut App) -> gpui::accesskit::Node + 'static> Render for Probe<F> {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.node = Some((self.build)(window, cx));
            div()
        }
    }
    let probe = cx.update(|_, cx| cx.new(|_| Probe { build, node: None }));
    let viewport = cx.update(|window, _| window.viewport_size());
    let view = probe.clone();
    cx.draw(point(px(0.), px(0.)), viewport, move |_, _| {
        view.into_any_element()
    });
    probe
        .update(cx, |probe, _| probe.node.take())
        .expect("the node is built")
}

/// The surface of the open menu that holds `item`: the last fill of the
/// popover colour painted around it, over any page surface of that
/// colour.
pub(super) fn find_menu_surface(
    cx: &mut VisualTestContext,
    item: Bounds<Pixels>,
) -> Option<(u32, Bounds<Pixels>)> {
    cx.update(|window, cx| {
        let fill = Background::from(gpui_kit::component::Theme::global(cx).popover);
        let scale = window.scale_factor();
        let logical = |value: gpui_kit::ScaledPixels| px(value.as_f32() / scale);
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background == fill)
            .map(|quad| {
                let bounds = Bounds::from_corners(
                    point(logical(quad.bounds.left()), logical(quad.bounds.top())),
                    point(logical(quad.bounds.right()), logical(quad.bounds.bottom())),
                );
                (quad.order, bounds)
            })
            .filter(|(_, surface)| surface.contains(&item.center()))
            .max_by_key(|(order, _)| *order)
    })
}

/// The open menu's rows labelled `labels`, in order, where the last frame
/// drew them, inside or past the menu's fold: an item's whatever its
/// state, or a label's.
pub(crate) fn menu_rows(
    cx: &mut VisualTestContext,
    labels: &[&str],
) -> Vec<(String, Bounds<Pixels>)> {
    const ROLES: [&str; 7] = [
        "MenuItem",
        "MenuItem disabled",
        "MenuItemCheckBox True",
        "MenuItemCheckBox False",
        "MenuItemCheckBox True disabled",
        "MenuItemCheckBox False disabled",
        "Label",
    ];
    labels
        .iter()
        .filter_map(|label| {
            ROLES
                .iter()
                .find_map(|role| {
                    let selector = format!("menu-item: {label} · {role}");
                    cx.debug_bounds(Box::leak(selector.into_boxed_str()))
                })
                .map(|row| (label.to_string(), row))
        })
        .collect()
}

/// Asserts that the open menu, whose rows are `rows` (`at` names the
/// case), keeps them as the same menu draws them where they fit,
/// `uncapped`: each row both draw is as tall as there, and each two rows
/// that follow one another in both are as far apart, the gap between
/// groups included. The menu ends 8 px or more above the status bar and
/// cuts no row at its foot; with rows past that fold it always shows its
/// scrollbar, track and thumb, beside its rows rather than over them, and
/// with none it draws no scrollbar. Returns the menu's surface and
/// whether rows lie past its fold.
pub(crate) fn assert_menu_keeps_its_rows(
    cx: &mut VisualTestContext,
    at: &str,
    rows: &[(String, Bounds<Pixels>)],
    uncapped: &[(String, Bounds<Pixels>)],
) -> (Bounds<Pixels>, bool) {
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.01);
    let surface = rows
        .iter()
        .filter_map(|(_, row)| find_menu_surface(cx, *row))
        .max_by_key(|(order, _)| *order)
        .map(|(_, surface)| surface)
        .expect("the menu's surface");
    let scrolled_from_top = rows[0].1.top() < surface.top() - px(0.01);
    let status = crate::theme_editor::tests::status_bar_top(cx);
    assert!(
        surface.bottom() <= status - px(8.) + px(0.25),
        "{at}: the menu {surface:?} ends 8 px above the status bar at {status:?}"
    );
    let reference = |label: &str| uncapped.iter().position(|(name, _)| name == label);
    for (label, row) in rows {
        if let Some(ix) = reference(label) {
            let fits = uncapped[ix].1;
            assert!(
                near(row.size.height, fits.size.height),
                "{at}: {label:?} is {row:?}, {fits:?} where the menu fits"
            );
        }
        if !scrolled_from_top {
            assert!(
                row.bottom() <= surface.bottom() + px(0.01)
                    || row.top() >= surface.bottom() - px(0.01),
                "{at}: the menu {surface:?} cuts {label:?} at {row:?}"
            );
        }
    }
    for pair in rows.windows(2) {
        let ((above, first), (below, second)) = (&pair[0], &pair[1]);
        if let (Some(i), Some(j)) = (reference(above), reference(below))
            && j == i + 1
        {
            let fits = uncapped[j].1.top() - uncapped[i].1.top();
            assert!(
                near(second.top() - first.top(), fits),
                "{at}: {below:?} at {second:?} lies {:?} below {above:?} at {first:?}, \
                 {fits:?} where the menu fits",
                second.top() - first.top()
            );
        }
    }
    let folded = scrolled_from_top
        || rows
            .iter()
            .any(|(_, row)| row.top() >= surface.bottom() - px(0.01));
    let scrollbar = cx.debug_bounds("popup-menu-scrollbar");
    if !folded {
        assert!(
            scrollbar.is_none(),
            "{at}: a menu whose rows fit draws no scrollbar"
        );
        return (surface, folded);
    }
    assert!(scrollbar.is_some(), "{at}: the menu has its scrollbar");
    // The scrollbar as the last frame painted it: the opaque fills other
    // than the menu's own in the track along its right edge, its thumb
    // narrower than the track.
    let width = gpui_kit::base::Scrollbar::width();
    let track = surface.right() - width;
    let bar: Vec<Bounds<Pixels>> = cx.update(|window, cx| {
        let fill = Background::from(gpui_kit::component::Theme::global(cx).popover);
        let scale = window.scale_factor();
        let logical = |value: gpui_kit::ScaledPixels| px(value.as_f32() / scale);
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background != fill && !quad.background.is_transparent())
            .map(|quad| {
                Bounds::from_corners(
                    point(logical(quad.bounds.left()), logical(quad.bounds.top())),
                    point(logical(quad.bounds.right()), logical(quad.bounds.bottom())),
                )
            })
            .filter(|quad| {
                quad.left() >= track - px(0.01)
                    && quad.right() <= surface.right() + px(0.01)
                    && quad.top() >= surface.top() - px(0.01)
                    && quad.bottom() <= surface.bottom() + px(0.01)
            })
            .collect()
    });
    assert!(
        bar.iter().any(|quad| quad.size.width < width - px(0.01)),
        "{at}: the menu shows its scrollbar's thumb while rows lie past its fold: {bar:?}"
    );
    for quad in &bar {
        for (label, row) in rows {
            assert!(
                row.right() <= quad.left() + px(0.01),
                "{at}: the scrollbar's {quad:?} covers {label:?} at {row:?}"
            );
        }
    }
    (surface, folded)
}

/// Sizes the test window as the Linux backend reports a window `size`
/// logical pixels at `scale` (`content_size_at` in `vendor/gpui-pre-linux`'s
/// `wayland/window.rs`): its drawable's device size, each side rounded
/// half away from zero, divided by the scale, which is the size GPUI lays
/// the root out at; then sets the scale. The test platform reports the
/// size it is given, and a resize takes its own factor, 2, as the
/// window's scale again (`Window::bounds_changed`), so the scale is set
/// after the resize; the caller asserts `window.scale_factor()` once it
/// has drawn.
pub(crate) fn simulate_window_at_scale(cx: &mut VisualTestContext, size: Size<Pixels>, scale: f32) {
    cx.simulate_resize(size.to_device_pixels(scale).to_pixels(scale));
    cx.update(|window, _| window.set_scale_factor(scale));
}

/// Reads the working state again as the watcher asks after a change
/// made outside the app, a quiet read that moves no focus, and draws
/// once its rows have landed.
pub(super) fn watcher_reload(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.queue_automatic_refresh(
                crate::local_refresh::LocalChange {
                    git: true,
                    worktree: true,
                    ..Default::default()
                },
                window,
                cx,
            )
        })
    });
    for _ in 0..8 {
        if !app.read_with(cx, |app, _| app.automatic.quiet_read_requested()) {
            break;
        }
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
    }
    crate::path_filter::filters_land(app, cx);
    draw(cx);
    draw(cx);
}

/// What holds focus in Working Changes' Tab order: the list, the title,
/// a row control by its selector, or something else.
pub(crate) fn working_stop(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> String {
    cx.update(|window, cx| {
        let app = app.read(cx);
        if app.file_focus.is_focused(window) {
            "the list".into()
        } else if app
            .commit_title
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            "the title".into()
        } else {
            app.focused_row_control(window, cx)
                .unwrap_or_else(|| "something else".into())
        }
    })
}

/// Chooses the file row `index` in `area` and puts focus on the list, as
/// an arrow key leaves them.
pub(super) async fn choose_working_row(
    app: &Entity<GitTurtle>,
    index: usize,
    area: gitturtle_core::ChangeArea,
    cx: &mut VisualTestContext,
) {
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.choose_working_selection(index, area, false, false, window, cx);
            window.focus(&app.file_focus, cx);
            app.focus_ring.mark(window);
        })
    });
    settle(app, cx).await;
    draw(cx);
}

/// The fills painted exactly over a control's bounds.
pub(crate) fn painted_fills(
    cx: &mut VisualTestContext,
    selector: &'static str,
) -> Vec<gpui_kit::Background> {
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let near = |device: gpui_kit::ScaledPixels, logical: Pixels| {
            (device.as_f32() - logical.as_f32() * scale).abs() < 0.5
        };
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                !quad.background.is_transparent()
                    && near(quad.bounds.left(), bounds.left())
                    && near(quad.bounds.top(), bounds.top())
                    && near(quad.bounds.right(), bounds.right())
                    && near(quad.bounds.bottom(), bounds.bottom())
            })
            .map(|quad| quad.background)
            .collect()
    })
}

/// What the last frame's quads leave visible just inside the middle of
/// each side of `selector`'s bounds, left, top, right and bottom: the
/// last quad painted there within its content mask, its border color in
/// a bordered side's band and its fill elsewhere. GPUI paints a border as
/// side-masked quads, so this reads their union, and a later quad, such
/// as a divider drawn over an edge, wins.
pub(super) fn painted_sides(
    cx: &mut VisualTestContext,
    selector: &'static str,
) -> [Option<gpui_kit::Background>; 4] {
    let bounds = cx.debug_bounds(selector).expect(selector);
    painted_sides_of(cx, bounds)
}

/// [`painted_sides`] for `bounds`.
pub(super) fn painted_sides_of(
    cx: &mut VisualTestContext,
    bounds: Bounds<Pixels>,
) -> [Option<gpui_kit::Background>; 4] {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let quads = window.painted_quads();
        // Half a device pixel inside each edge.
        let inset = px(0.5 / scale);
        let center = bounds.center();
        [
            point(bounds.left() + inset, center.y),
            point(center.x, bounds.top() + inset),
            point(bounds.right() - inset, center.y),
            point(center.x, bounds.bottom() - inset),
        ]
        .map(|position| {
            let (x, y) = (position.x.as_f32() * scale, position.y.as_f32() * scale);
            let contains = |area: gpui_kit::Bounds<gpui_kit::ScaledPixels>| {
                x >= area.left().as_f32()
                    && x < area.right().as_f32()
                    && y >= area.top().as_f32()
                    && y < area.bottom().as_f32()
            };
            quads.iter().rev().find_map(|quad| {
                if !contains(quad.bounds) || !contains(quad.content_mask.bounds) {
                    return None;
                }
                let (area, widths) = (quad.bounds, quad.border_widths);
                let in_border = x < area.left().as_f32() + widths.left.as_f32()
                    || x >= area.right().as_f32() - widths.right.as_f32()
                    || y < area.top().as_f32() + widths.top.as_f32()
                    || y >= area.bottom().as_f32() - widths.bottom.as_f32();
                if in_border && quad.border_color.a > 0. {
                    Some(gpui_kit::Background::from(quad.border_color))
                } else {
                    (!quad.background.is_transparent()).then_some(quad.background)
                }
            })
        })
    })
}

/// The lines `text` takes when the window lays it out `room` wide at
/// `size` and `weight` in the interface font, the bundled IBM Plex Sans
/// a Linux session draws `.SystemUIFont` in.
#[cfg(target_os = "linux")]
pub(crate) fn interface_lines(
    text: &str,
    size: Pixels,
    weight: FontWeight,
    room: Pixels,
) -> Vec<String> {
    let system = gpui_kit::WindowTextSystem::new(crate::desktop_text::interface_text());
    let run = gpui_kit::TextRun {
        len: text.len(),
        font: gpui_kit::Font {
            weight,
            ..gpui_kit::font(".SystemUIFont")
        },
        color: gpui_kit::Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = system
        .shape_text(text.to_owned().into(), size, &[run], Some(room), None)
        .unwrap();
    let line = &shaped[0];
    let mut starts = vec![0];
    starts.extend(line.wrap_boundaries().iter().map(|boundary| {
        line.unwrapped_layout.runs[boundary.run_ix].glyphs[boundary.glyph_ix].index
    }));
    starts.push(text.len());
    starts
        .windows(2)
        .map(|span| text[span[0]..span[1]].trim().to_owned())
        .collect()
}

/// The edge colors of the quads the last frame painted exactly at
/// `selector`'s bounds with a border on all four sides, each color once:
/// GPUI paints a border once per side.
pub(crate) fn painted_edges(
    cx: &mut VisualTestContext,
    selector: &'static str,
) -> Vec<gpui_kit::Hsla> {
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let near = |device: gpui_kit::ScaledPixels, logical: Pixels| {
            (device.as_f32() - logical.as_f32() * scale).abs() < 0.5
        };
        let mut edges = Vec::new();
        for quad in window.painted_quads() {
            let widths = quad.border_widths;
            if [widths.top, widths.right, widths.bottom, widths.left]
                .into_iter()
                .all(|width| width.as_f32() > 0.)
                && near(quad.bounds.left(), bounds.left())
                && near(quad.bounds.top(), bounds.top())
                && near(quad.bounds.right(), bounds.right())
                && near(quad.bounds.bottom(), bounds.bottom())
                && !edges.contains(&quad.border_color)
            {
                edges.push(quad.border_color);
            }
        }
        edges
    })
}

/// The boundaries of History's visible column headers, left to right, and
/// the width History last recorded.
pub(super) fn history_columns(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
) -> (f32, Vec<(Pixels, Pixels)>) {
    // The selector each header draws: `history-column-` and its
    // `ColumnId` discriminant.
    const HEADERS: [&str; columns::ColumnId::ALL.len()] = [
        "history-column-0",
        "history-column-1",
        "history-column-2",
        "history-column-3",
        "history-column-4",
        "history-column-5",
    ];
    let boundaries = HEADERS
        .into_iter()
        .filter_map(|header| cx.debug_bounds(header))
        .map(|bounds| (bounds.left(), bounds.right()))
        .collect();
    (app.read_with(cx, |app, _| app.history_width), boundaries)
}

/// The newest commit of [`references_script`], a merge that HEAD's
/// `main`, `feature/alpha`, `release` and `origin/main` point at.
pub(super) const MERGE_SUBJECT: &str =
    "Merge the side work so this subject has to truncate in narrow History";

/// The side branch's commit, which `side` alone points at, on lane 1.
pub(super) const SIDE_SUBJECT: &str = "Side work";

pub(super) fn references_script(linear: usize) -> String {
    let mut input = String::new();
    let mut commit = |reference: &str,
                      mark: usize,
                      from: Option<usize>,
                      merge: Option<usize>,
                      message: &str| {
        input.push_str(&format!(
            "commit {reference}\nmark :{mark}\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata {}\n{message}\n",
            1_700_000_000 + mark,
            message.len(),
        ));
        if let Some(from) = from {
            input.push_str(&format!("from :{from}\n"));
        }
        if let Some(merge) = merge {
            input.push_str(&format!("merge :{merge}\n"));
        }
        input.push_str(&format!(
            "M 100644 inline notes.txt\ndata {}\n{mark}\n\n",
            mark.to_string().len() + 1
        ));
    };
    for mark in 1..=linear {
        commit(
            "refs/heads/main",
            mark,
            None,
            None,
            &format!("Linear {mark}"),
        );
    }
    commit(
        "refs/heads/side",
        linear + 1,
        Some(linear),
        None,
        SIDE_SUBJECT,
    );
    commit(
        "refs/heads/main",
        linear + 2,
        Some(linear),
        None,
        "Main work",
    );
    commit(
        "refs/heads/main",
        linear + 3,
        None,
        Some(linear + 1),
        MERGE_SUBJECT,
    );
    for reference in [
        "refs/heads/feature/alpha",
        "refs/heads/release",
        "refs/remotes/origin/main",
    ] {
        input.push_str(&format!("reset {reference}\nfrom :{}\n\n", linear + 3));
    }
    input + "done\n"
}

/// The bounds the last frame drew `selector` at, for a selector built at
/// run time.
pub(crate) fn bounds_of(cx: &mut VisualTestContext, selector: String) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(selector.leak())
}

/// The index of the loaded commit whose subject is `subject`.
pub(super) fn commit_index(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    subject: &str,
) -> usize {
    app.read_with(cx, |app, _| {
        app.commits
            .iter()
            .position(|commit| commit.subject == subject)
            .expect(subject)
    })
}

/// The bounds `bounds` takes as an AccessKit node: physical window pixels.
pub(super) fn node_bounds(
    cx: &mut VisualTestContext,
    bounds: Bounds<Pixels>,
) -> gpui::accesskit::Rect {
    let scale = cx.update(|window, _| f64::from(window.scale_factor()));
    gpui::accesskit::Rect {
        x0: f64::from(f32::from(bounds.left())) * scale,
        y0: f64::from(f32::from(bounds.top())) * scale,
        x1: f64::from(f32::from(bounds.right())) * scale,
        y1: f64::from(f32::from(bounds.bottom())) * scale,
    }
}

/// Run `git` in a fixture repository without the developer's config.
pub(crate) fn fixture_git(repository: &std::path::Path, args: &[&str]) {
    let output = fixture_git_output(repository, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// [`fixture_git`]'s run and what it printed, for a command expected to
/// fail, as a merge that stops on a conflict, or to report something.
pub(crate) fn fixture_git_output(
    repository: &std::path::Path,
    args: &[&str],
) -> std::process::Output {
    let mut command = std::process::Command::new("git");
    command
        .arg("-C")
        .arg(repository)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_PARAMETERS",
    ] {
        command.env_remove(name);
    }
    command.env(
        crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
        crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
    );
    command.output().unwrap()
}

/// Gives the fixture repository at `repository` a commit identity of its
/// own, the committer its history names. The app reads the repository's
/// effective identity, a developer's global configuration included, and
/// the identity lays out the composer: with one, the composer keeps room
/// for its description and the Changes list gets less. A fixture without
/// its own identity therefore drew one way under the gate's empty global
/// configuration and another on a machine whose configuration names its
/// developer. A test that needs no identity sets empty values, which
/// win over global ones too.
pub(crate) fn fixture_identity(repository: &std::path::Path) {
    fixture_git(repository, &["config", "user.name", "Fixture"]);
    fixture_git(
        repository,
        &["config", "user.email", "fixture@example.invalid"],
    );
}

/// A new, empty repository at `path` on `main`, with its own commit
/// identity ([`fixture_identity`]).
pub(crate) fn fixture_repository(path: impl AsRef<std::path::Path>) -> GitRepository {
    let path = path.as_ref();
    crate::test_support::git_fixture::init_fixture_repo(path).unwrap();
    GitRepository::open(path).unwrap()
}

/// Draw, advancing simulated time past debounces, until `done` holds
/// while the reader and operation executors answer on their threads.
pub(crate) fn wait_until(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
    what: &str,
    mut done: impl FnMut(&GitTurtle) -> bool,
) {
    for _ in 0..1000 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        draw(cx);
        if app.read_with(cx, |app, _| done(app)) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("{what} never happened");
}

/// Press the platform's Refresh shortcut (Ctrl+R, Cmd+R on macOS).
pub(super) async fn press_refresh(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        crate::shortcuts::bind_keys(cx);
        let focus = app.read(cx).app_focus.clone();
        window.focus(&focus, cx);
    });
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-r"
    } else {
        "ctrl-r"
    });
    settle(app, cx).await;
}

pub(crate) async fn opened_repository_window<'a>(
    cx: &'a mut TestAppContext,
    repo: &gitturtle_core::GitRepository,
) -> (Entity<GitTurtle>, &'a mut VisualTestContext) {
    use gpui_kit::component::Root;
    use std::{cell::RefCell, rc::Rc};

    cx.executor().allow_parking();
    init_app(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let initial = repo.path().to_owned();
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let observed = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            GitTurtle::new(
                Some(initial),
                Preferences::default(),
                repository_tabs::Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            )
        });
        *captured.borrow_mut() = Some(app.clone());
        Root::new(app, window, cx)
    });
    let app = observed.borrow_mut().take().unwrap();
    cx.simulate_resize(size(px(1000.), px(680.)));
    settle(&app, cx).await;
    app.read_with(cx, |app, _| app.file_paths.drain());
    land_recent_saves_for_test(&app, cx);
    (app, cx)
}
