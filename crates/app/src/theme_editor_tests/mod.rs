use super::{EditTrace, STATUS_BAR_HEIGHT, ThemeForm, init};
use crate::appearance::{
    Palette, ThemeChoice,
    custom::{CustomTheme, ThemeSelection, TokenKind},
};
use crate::preferences::MAX_CUSTOM_THEMES;
use crate::*;
use std::{cell::RefCell, rc::Rc};

mod trace_and_reconciler;

fn open_app(cx: &mut TestAppContext) -> (Entity<GitTurtle>, &mut VisualTestContext) {
    // GitTurtle::new starts a real preferences worker; saves reply from it.
    cx.executor().allow_parking();
    crate::views::tests::init_app(cx);
    cx.update(|cx| {
        init(cx);
    });
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let output = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            GitTurtle::new(
                None,
                Preferences::default(),
                repository_tabs::Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            )
        });
        *output.borrow_mut() = Some(app.clone());
        gpui_kit::component::Root::new(app, window, cx)
    });
    let app = captured.borrow().as_ref().unwrap().clone();
    // Tall enough that the Your themes card is on screen without scrolling.
    cx.simulate_resize(size(px(1440.), px(2400.)));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            // Startup applies the saved selection before the first frame.
            app.apply_appearance(window, cx);
            app.show_settings(window, cx)
        })
    });
    settle(cx);
    (app, cx)
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
}

fn bounds(cx: &mut VisualTestContext, selector: String) -> Bounds<Pixels> {
    let selector: &'static str = selector.leak();
    settings::shown(cx, selector).unwrap_or_else(|| panic!("{selector} is rendered"))
}

/// Deliver the next frame (and its coalesced preview), then draw.
fn next_frame(cx: &mut VisualTestContext) -> usize {
    let ran = cx.update(|window, cx| window.simulate_next_frame(cx));
    settle(cx);
    ran
}

/// Settle until `done` holds, letting the real preference writer thread
/// answer: each round drains the writer, which holds the test clock, and
/// settles to handle its replies. A reply may submit another job, as an
/// accepted import's read submits its save, which the next round drains.
fn wait_for(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    for round in 0..=WRITER_ROUNDS {
        settle(cx);
        if done(cx) {
            return;
        }
        if round < WRITER_ROUNDS {
            cx.read(|cx| app.read(cx).preferences_writer.drain());
        }
    }
    panic!("the preference writer answered, but not as expected");
}

/// The writer jobs one wait follows: a save, or an import's read and the
/// save its reply submits, and the store's answer to either.
const WRITER_ROUNDS: usize = 4;

fn form(cx: &mut VisualTestContext, app: &Entity<GitTurtle>) -> Entity<ThemeForm> {
    cx.read(|cx| app.read(cx).theme_editor.form.clone())
        .expect("the theme editor is open")
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = settings::shown(cx, selector).unwrap_or_else(|| panic!("{selector} is rendered"));
    cx.simulate_click(bounds.center(), Modifiers::default());
    settle(cx);
}

/// One native frame in GPUI's order: the frame callbacks registered so far
/// run, then the window draws once. The test app also draws a dirty window
/// whenever it flushes effects; here that flush follows the frame's draw.
fn native_frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

/// A full key press as native input, observed right after the frame that
/// follows the key-up. See [`key_frames`].
fn key_frame<R>(
    cx: &mut VisualTestContext,
    key: &str,
    observe: impl FnOnce(&mut Window, &mut App) -> R,
) -> R {
    key_frames(cx, key, |_, _| (), observe).1
}

/// A full key press as native input: the key-down, the display frame that
/// follows it, the key-up, and the frame that follows that. Each frame runs
/// the frame callbacks registered so far and then draws once; `down` and
/// `up` observe the window right after those two draws. Natively a key
/// draws nothing by itself (GPUI draws a dirty window before dispatching
/// the next key, here the key-up), while the test app would draw as soon
/// as the input's effects flush, before any callback; so the whole press
/// shares one update and nothing else draws in between.
fn key_frames<D, U>(
    cx: &mut VisualTestContext,
    key: &str,
    down: impl FnOnce(&mut Window, &mut App) -> D,
    up: impl FnOnce(&mut Window, &mut App) -> U,
) -> (D, U) {
    fn frame(window: &mut Window, cx: &mut App) {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    }
    let keystroke =
        Keystroke::parse_with_os(key, crate::shortcuts::host_os()).expect("a keystroke");
    let observed = cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        );
        frame(window, cx);
        let down = down(window, cx);
        window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        frame(window, cx);
        (down, up(window, cx))
    });
    cx.run_until_parked();
    observed
}

/// [`wait_for`] without drawing a frame: each round drains the writer
/// and parks to deliver its replies.
fn wait_without_drawing(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    for round in 0..=WRITER_ROUNDS {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        if round < WRITER_ROUNDS {
            cx.read(|cx| app.read(cx).preferences_writer.drain());
        }
    }
    panic!("the preference writer answered, but not as expected");
}

fn applied(cx: &mut VisualTestContext) -> Palette {
    cx.read(crate::appearance::palette)
}

/// Wait until the preference writer has answered everything submitted so
/// far, without drawing. The executor is serialized, so a job queued now
/// runs after the pending save, and parking then delivers that save's
/// reply to the window. A test reads a store on disk only after this:
/// settling or parking alone does not wait for the writer's thread.
pub(crate) fn drain_preference_writer(cx: &mut VisualTestContext, app: &Entity<GitTurtle>) {
    cx.read(|cx| app.read(cx).preferences_writer.drain());
    cx.run_until_parked();
}

/// The palette of every draw since the last call, and clear the record.
fn drawn(cx: &mut VisualTestContext, app: &Entity<GitTurtle>) -> Vec<Palette> {
    cx.update(|_, cx| app.update(cx, |app, _| std::mem::take(&mut app.draws)))
}

/// Builds of the Settings picker's twenty built-in miniatures so far.
fn preview_renders(cx: &mut VisualTestContext, app: &Entity<GitTurtle>) -> usize {
    cx.read(|cx| {
        app.read(cx)
            .theme_previews
            .iter()
            .filter(|(drawn, _)| matches!(drawn, ThemeSelection::BuiltIn(_)))
            .map(|(_, body)| body.read(cx).renders())
            .sum()
    })
}

/// Builds of each custom card's miniature so far, by theme id.
fn custom_preview_renders(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
) -> Vec<(u32, usize)> {
    cx.read(|cx| {
        app.read(cx)
            .theme_previews
            .iter()
            .filter_map(|(drawn, body)| match drawn {
                ThemeSelection::Custom(id) => Some((*id, body.read(cx).renders())),
                ThemeSelection::BuiltIn(_) | ThemeSelection::Omarchy => None,
            })
            .collect()
    })
}

/// Palette changes each custom card's miniature has taken, by theme id.
fn custom_palette_changes(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
) -> Vec<(u32, usize)> {
    cx.read(|cx| {
        app.read(cx)
            .theme_previews
            .iter()
            .filter_map(|(drawn, body)| match drawn {
                ThemeSelection::Custom(id) => Some((*id, body.read(cx).palette_changes())),
                ThemeSelection::BuiltIn(_) | ThemeSelection::Omarchy => None,
            })
            .collect()
    })
}

/// Whether the picker marks `selection`'s card as the active theme.
fn card_checked(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
    selection: ThemeSelection,
) -> bool {
    let miniature = cx.read(|cx| app.read(cx).theme_preview_body(selection).entity_id());
    let selector: &'static str = format!("theme-check-{miniature}").leak();
    settings::page_shows(cx, selector)
}

/// Whether the picker shows the readability glyph on `selection`'s card.
fn card_warned(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
    selection: ThemeSelection,
) -> bool {
    let miniature = cx.read(|cx| app.read(cx).theme_preview_body(selection).entity_id());
    let selector: &'static str = format!("theme-warning-{miniature}").leak();
    settings::page_shows(cx, selector)
}

/// Palette applications through `apply_appearance` so far.
fn applications(cx: &mut VisualTestContext, app: &Entity<GitTurtle>) -> usize {
    cx.read(|cx| app.read(cx).theme_editor.preview_applications)
}

fn submissions(cx: &mut VisualTestContext, app: &Entity<GitTurtle>) -> (u64, bool, bool) {
    cx.read(|cx| {
        let app = app.read(cx);
        (app.generation, app.task.is_some(), app.loading.is_some())
    })
}

/// Builds of the cached Settings page so far (`settings::SettingsPage`).
fn page_renders(cx: &mut VisualTestContext, app: &Entity<GitTurtle>) -> usize {
    cx.read(|cx| app.read(cx).settings_page_for_test().read(cx).renders())
}

/// Builds of the open editor's form so far.
fn form_renders(cx: &mut VisualTestContext, form: &Entity<ThemeForm>) -> usize {
    cx.read(|cx| form.read(cx).renders)
}

/// Settle, run `act`, flush its effects, and return how many times the
/// Settings page was built and the window drawn as a result. Nothing here
/// asks for a frame: the draws are the ones the input's own effects ask
/// for, so a page build counted here came from a notification or a
/// refresh that the input caused.
fn page_builds_after(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
    act: impl FnOnce(&mut VisualTestContext),
) -> (usize, usize) {
    settle(cx);
    let page = page_renders(cx, app);
    let draws = draw_count(cx, app);
    act(cx);
    cx.run_until_parked();
    (page_renders(cx, app) - page, draw_count(cx, app) - draws)
}

/// Take the pointer off the window, so no hovered control's tooltip
/// timer or hover state joins the frames under test.
fn mouse_away(cx: &mut VisualTestContext) {
    cx.simulate_mouse_move(point(px(-8.), px(-8.)), None, Modifiers::default());
    settle(cx);
}

/// An empty repository in a temporary directory.
fn repository_fixture() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(directory.path())
        .args([
            "-c",
            "init.templateDir=",
            "init",
            "-q",
            "--initial-branch=main",
        ])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env(
            crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
            crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
        )
        .status()
        .unwrap();
    assert!(status.success(), "git init");
    directory
}

/// The window y of the status bar's top border. Matches the bar by its
/// geometry (a top-bordered quad spanning the drawable's width to its last
/// row) rather than a selector, because the status bar has no debug
/// selector of its own, and ensures that when a test's font size changes,
/// the bar is still [`STATUS_BAR_HEIGHT`] tall at that size.
///
/// The test window's height must be an integer number of points so
/// [`Window::viewport_size`] equals the drawable's height divided by the
/// scale factor. Otherwise a test that checks a popup's bottom against
/// `viewport.height - status_bar_height` compares a point coordinate that
/// falls on half a device pixel, the bar ended a device pixel short of
/// it. It is [`STATUS_BAR_HEIGHT`] tall at the interface text size, to
/// the device pixel.
pub(crate) fn status_bar_top(cx: &mut VisualTestContext) -> Pixels {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let drawable = window.viewport_size().to_device_pixels(scale);
        let (right, foot) = (
            ScaledPixels::from(drawable.width),
            ScaledPixels::from(drawable.height),
        );
        let none = ScaledPixels(0.);
        let mut bars: Vec<_> = window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                let widths = quad.border_widths;
                widths.top > none
                    && [widths.right, widths.bottom, widths.left]
                        .iter()
                        .all(|width| *width == none)
                    && quad.bounds.left() == none
                    && quad.bounds.right() == right
                    && quad.bounds.bottom() == foot
            })
            .map(|quad| quad.bounds.top())
            .collect();
        bars.dedup();
        let [top] = bars[..] else {
            panic!(
                "one status bar ending on the drawable's last column and row, \
                 {drawable:?} at {scale}: {bars:?}"
            )
        };
        let tall = window.pixel_snap(appearance::ui_size(STATUS_BAR_HEIGHT));
        assert_eq!(
            foot - top,
            ScaledPixels((f32::from(tall) * scale).round()),
            "the status bar is STATUS_BAR_HEIGHT tall at the text size, {tall:?} at {scale}"
        );
        px(top.as_f32() / scale)
    })
}

/// Harbor (id 7, based on Nord) is saved and active.
fn with_active_harbor(cx: &mut VisualTestContext, app: &Entity<GitTurtle>) -> CustomTheme {
    let theme = CustomTheme::from_base(7, "Harbor", ThemeChoice::Nord);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_custom_themes(vec![theme.clone()], cx);
            app.settings.theme = ThemeSelection::Custom(7);
            app.apply_appearance(window, cx);
        })
    });
    settle(cx);
    theme
}

/// Keyboard-only: from the card, Tab past New theme…, Import…, Edit… and
/// Export… reaches Delete…, and Space opens the alert as a native input.
/// The frame after the key draws the alert; the next frame runs its
/// callbacks, then draws.
fn open_delete_alert(cx: &mut VisualTestContext, app: &Entity<GitTurtle>) {
    let card = cx.update(|_, cx| app.read(cx).theme_editor.card_focus(cx));
    cx.update(|window, cx| {
        card.focus(window, cx);
        window.focus_next(cx);
    });
    cx.simulate_keystrokes("tab tab tab tab");
    settle(cx);
    assert!(
        cx.update(|window, cx| card.contains_focused(window, cx)),
        "Delete… is the fifth tab stop in the card"
    );
    assert!(key_frame(cx, "space", |window, cx| window.has_active_dialog(cx)));
    native_frame(cx);
    assert!(cx.debug_bounds("delete-theme-cancel").is_some());
    assert!(cx.debug_bounds("delete-theme-confirm").is_some());
}

/// The card's current export or import result.
fn transfer_result(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
) -> (Option<String>, Option<String>, bool) {
    cx.read(|cx| {
        let state = &app.read(cx).theme_editor;
        (
            state.notice.clone(),
            state.error.clone(),
            state.transfer_pending,
        )
    })
}

/// Occupy the preference executor until the returned sender is dropped.
/// A transfer whose file work is on that executor can make no progress
/// meanwhile; one that read or wrote on the UI thread would finish anyway.
fn hold_preference_executor(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
) -> std::sync::mpsc::Sender<()> {
    hold_preference_executor_reached(cx, app).0
}

/// [`hold_preference_executor`], and a receiver that answers once the
/// writer starts the hold: the executor is serialized, so every job
/// submitted before the hold has then answered.
fn hold_preference_executor_reached(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
) -> (std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>) {
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let (started, reached) = std::sync::mpsc::channel::<()>();
    let _reply = cx.read(|cx| {
        app.read(cx).preferences_writer.submit(move || {
            let _ = started.send(());
            let _ = wait.recv();
            Ok(())
        })
    });
    settle(cx);
    (release, reached)
}

/// The probe paints of `gitturtle.theme_edit_frame_ms` since the last
/// call, and clear the record.
fn edit_traces(cx: &mut VisualTestContext, app: &Entity<GitTurtle>) -> Vec<EditTrace> {
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            std::mem::take(&mut app.theme_editor.edit_traces)
        })
    })
}

fn draw_count(cx: &mut VisualTestContext, app: &Entity<GitTurtle>) -> usize {
    cx.read(|cx| app.read(cx).draws.len())
}

fn seed_themes(cx: &mut VisualTestContext, app: &Entity<GitTurtle>, count: u32) {
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            let themes = (1..=count)
                .map(|n| {
                    let base = ThemeChoice::ALL[(n as usize - 1) % ThemeChoice::ALL.len()];
                    CustomTheme::from_base(n, format!("Seed {n:02}"), base)
                })
                .collect();
            app.set_custom_themes(themes, cx);
            cx.notify();
        })
    });
    settle(cx);
}
