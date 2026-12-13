use super::omarchy::*;
use crate::appearance::{Palette, ResolvedThemeExt as _, ThemeChoice, custom::ThemeSelection};
use crate::preferences::AppSettingsExt as _;
use gpui_kit::{self as gpui, AppContext as _, Entity, TestAppContext, VisualTestContext};
use palette::{
    COLORS_FILE, LIGHT_MARKER, MAX_NAME_FILE_BYTES, NAME_FILE, THEME_DIRECTORY, runs_omarchy,
};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

const TOKYO_NIGHT: &[u8] = include_bytes!("../tests/fixtures/omarchy/tokyo-night.toml");
const WHITE: &[u8] = include_bytes!("../tests/fixtures/omarchy/white.toml");
const LATTE: &[u8] = include_bytes!("../tests/fixtures/omarchy/catppuccin-latte.toml");

fn mapped(bytes: &[u8]) -> Mapped {
    palette::map(&palette::parse(bytes, false).unwrap())
}

/// A stand-in for `current/`: `theme/colors.toml`, `theme.name` and a `background` link.
fn current(parent: &Path, colors: &[u8], name: &str) -> PathBuf {
    let root = parent.join("current");
    std::fs::create_dir_all(root.join(THEME_DIRECTORY).join("backgrounds")).unwrap();
    std::fs::write(root.join(THEME_DIRECTORY).join(COLORS_FILE), colors).unwrap();
    std::fs::write(root.join(NAME_FILE), format!("{name}\n")).unwrap();
    std::os::unix::fs::symlink(
        root.join(THEME_DIRECTORY).join("backgrounds"),
        root.join("background"),
    )
    .unwrap();
    root
}

/// A first launch takes Omarchy's defaults exactly when Settings would offer the card: a
/// regular `colors.toml`, linked or not, even an unusable one; never a missing file, a
/// directory, a FIFO, a dangling link or a missing `current/`.
#[test]
fn a_first_launch_finds_omarchy_where_the_card_is_offered() {
    let fixture = tempfile::tempdir().unwrap();
    assert!(!runs_omarchy(&fixture.path().join("current")));
    let root = current(fixture.path(), TOKYO_NIGHT, "tokyo-night");
    let colors = root.join(THEME_DIRECTORY).join(COLORS_FILE);
    let agrees = |expected: bool| {
        assert_eq!(runs_omarchy(&root), expected);
        assert_eq!(read(&root).available, expected);
    };
    agrees(true);
    std::fs::write(&colors, b"not = [toml").unwrap();
    agrees(true);

    let elsewhere = fixture.path().join("white.toml");
    std::fs::write(&elsewhere, WHITE).unwrap();
    std::fs::remove_file(&colors).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &colors).unwrap();
    agrees(true);
    std::fs::remove_file(&elsewhere).unwrap();
    agrees(false);
    std::fs::remove_file(&colors).unwrap();
    agrees(false);

    std::fs::create_dir(&colors).unwrap();
    agrees(false);
    std::fs::remove_dir(&colors).unwrap();
    let fifo = std::ffi::CString::new(colors.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: `fifo` is a valid NUL-terminated path inside the test tempdir.
    let created = unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) };
    assert_eq!(created, 0);
    agrees(false);
}

/// A readable theme is offered with its name; a missing, special, oversized, malformed or
/// unnamed one says why or falls back to the plain caption, without blocking on a FIFO.
#[test]
fn reads_report_what_they_found() {
    let fixture = tempfile::tempdir().unwrap();
    let root = current(fixture.path(), TOKYO_NIGHT, "tokyo-night");
    let colors = root.join(THEME_DIRECTORY).join(COLORS_FILE);
    assert_eq!(
        read(&root),
        Reading {
            available: true,
            name: Some("Tokyo Night".into()),
            outcome: Ok(mapped(TOKYO_NIGHT)),
        }
    );

    // A linked colors.toml is followed.
    let elsewhere = fixture.path().join("white.toml");
    std::fs::write(&elsewhere, WHITE).unwrap();
    std::fs::remove_file(&colors).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &colors).unwrap();
    assert_eq!(read(&root).outcome, Ok(mapped(WHITE)));
    std::fs::remove_file(&colors).unwrap();

    let unavailable = |problem: &str| (false, Err::<Mapped, String>(problem.into()));
    let seen = |root: &Path| {
        let reading = read(root);
        (reading.available, reading.outcome)
    };
    assert_eq!(seen(&root), unavailable("colors.toml is missing"));
    std::fs::create_dir(&colors).unwrap();
    assert_eq!(
        seen(&root),
        unavailable("colors.toml is not a regular file")
    );
    std::fs::remove_dir(&colors).unwrap();
    let fifo = std::ffi::CString::new(colors.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: `fifo` is a valid NUL-terminated path inside the test tempdir.
    let created = unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) };
    assert_eq!(created, 0);
    assert_eq!(
        seen(&root),
        unavailable("colors.toml is not a regular file")
    );
    std::fs::remove_file(&colors).unwrap();

    let mut oversized = TOKYO_NIGHT.to_vec();
    oversized.resize(palette::MAX_COLORS_BYTES + 4096, b'\n');
    std::fs::write(&colors, &oversized).unwrap();
    assert_eq!(
        seen(&root),
        (true, Err("colors.toml is larger than 16 KiB".into()))
    );
    std::fs::write(&colors, "[colors]\nbackground = \"#000000\"\n").unwrap();
    assert_eq!(
        seen(&root),
        (
            true,
            Err("colors.toml is missing a background color (background, bg or color0)".into())
        )
    );

    // A light theme that names no mode is light when light.mode sits beside it.
    let unnamed = std::str::from_utf8(TOKYO_NIGHT)
        .unwrap()
        .replace("mode = \"dark\"", "");
    std::fs::write(&colors, &unnamed).unwrap();
    assert!(!read(&root).outcome.unwrap().is_light);
    std::fs::write(root.join(THEME_DIRECTORY).join(LIGHT_MARKER), b"").unwrap();
    assert!(read(&root).outcome.unwrap().is_light);

    // A file it may not read keeps the card, with the error's kind as the reason, as does
    // a theme directory it may not search. Root reads either, so this needs a user.
    // SAFETY: `geteuid` has no preconditions and cannot fail.
    if unsafe { libc::geteuid() } != 0 {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |path: &Path, mode| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap()
        };
        let denied = (
            true,
            Err("colors.toml could not be read (permission denied)".into()),
        );
        mode(&colors, 0o000);
        assert_eq!(seen(&root), denied);
        mode(&colors, 0o600);
        let theme = root.join(THEME_DIRECTORY);
        mode(&theme, 0o000);
        assert_eq!(seen(&root), denied);
        mode(&theme, 0o700);
    }

    std::fs::write(&colors, TOKYO_NIGHT).unwrap();
    for unusable in [&b""[..], b"\xff\xfe", &[b'a'; MAX_NAME_FILE_BYTES + 1]] {
        std::fs::write(root.join(NAME_FILE), unusable).unwrap();
        assert_eq!(read(&root).name, None);
    }
    std::fs::remove_file(root.join(NAME_FILE)).unwrap();
    let reading = read(&root);
    assert_eq!(reading.name, None);
    assert_eq!(
        Shown::default().after(reading).description(),
        "Follows your desktop"
    );
}

fn open_app(cx: &mut TestAppContext) -> (Entity<crate::GitTurtle>, &mut VisualTestContext) {
    // GitTurtle::new starts a real preferences worker, and the watcher delivers from
    // its own thread.
    cx.executor().allow_parking();
    crate::views::tests::init_app(cx);
    cx.update(|cx| {
        crate::theme_editor::init(cx);
    });
    let captured: Rc<std::cell::RefCell<Option<Entity<crate::GitTurtle>>>> = Rc::default();
    let output = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            crate::GitTurtle::new(
                None,
                crate::Preferences::default(),
                crate::repository_tabs::Session::default(),
                crate::activity::State::default(),
                crate::recovery_drafts::State::default(),
                window,
                cx,
            )
        });
        *output.borrow_mut() = Some(app.clone());
        gpui_kit::component::Root::new(app, window, cx)
    });
    let app = captured.borrow().clone().unwrap();
    (app, cx)
}

/// Wait (in real time, bounded) until the watcher has delivered an event for `path`.
/// Inotify keeps a watch's events in order, so every earlier write's event, and the
/// reread it asked for, is queued by then.
fn delivered(cx: &TestAppContext, path: &Path) {
    for _ in 0..500 {
        let seen = cx.read(|cx| {
            cx.global::<Follower>()
                .delivered
                .lock()
                .unwrap()
                .iter()
                .any(|delivered| delivered == path)
        });
        if seen {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the watcher delivered no event for {path:?}");
}

/// What `omarchy-theme-set` does: stage the next theme, remove `theme/`, move the staged
/// one into place, and only then rewrite `theme.name`; then an unrelated sentinel write
/// the test waits for.
fn switch(root: &Path, colors: &[u8], name: &str, sentinel: &str) {
    let next = root.join("next-theme");
    std::fs::create_dir_all(next.join("backgrounds")).unwrap();
    std::fs::write(next.join(COLORS_FILE), colors).unwrap();
    std::fs::remove_dir_all(root.join(THEME_DIRECTORY)).unwrap();
    std::fs::rename(&next, root.join(THEME_DIRECTORY)).unwrap();
    std::fs::write(root.join(NAME_FILE), format!("{name}\n")).unwrap();
    std::fs::write(root.join(sentinel), b"").unwrap();
}

/// While selected, a theme switch applies its palette once, after the writes settle; a
/// change of wallpaper applies nothing and reads nothing; rewriting the same theme reads
/// it again and applies nothing; and choosing another theme stops the watch.
#[gpui::test]
fn a_selected_theme_follows_each_switch_once(cx: &mut TestAppContext) {
    crate::local_refresh::require_native_watch();
    let fixture = tempfile::tempdir().unwrap();
    let root = current(fixture.path(), TOKYO_NIGHT, "tokyo-night");
    cx.update(|cx| drop(install(Some(root.clone()), cx)));
    let (app, cx) = open_app(cx);
    cx.run_until_parked();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.choose_theme(ThemeSelection::Omarchy, window, cx)
        })
    });
    cx.run_until_parked();
    assert!(cx.read(|cx| matches!(cx.global::<Follower>().watch, Watch::On(_))));
    assert_eq!(
        cx.read(crate::appearance::palette),
        mapped(TOKYO_NIGHT).palette
    );
    let applied = Rc::new(Cell::new(0));
    let count = applied.clone();
    cx.update(|_, cx| {
        cx.observe_global::<crate::appearance::GlobalPalette>(move |_| count.set(count.get() + 1))
            .detach()
    });
    let generation = |cx: &mut VisualTestContext| cx.read(|cx| cx.global::<Follower>().generation);

    switch(&root, WHITE, "white", "switched");
    delivered(cx, &root.join("switched"));
    cx.run_until_parked();
    assert_eq!(applied.get(), 0, "nothing applies before the writes settle");
    cx.executor().advance_clock(QUIET_PERIOD);
    cx.run_until_parked();
    assert_eq!(applied.get(), 1, "the switch applies once");
    assert_eq!(cx.read(crate::appearance::palette), mapped(WHITE).palette);
    assert_eq!(cx.read(|cx| card(cx).unwrap().description), "Follows White");

    let read_so_far = generation(cx);
    std::fs::remove_file(root.join("background")).unwrap();
    std::os::unix::fs::symlink(root.join("switched"), root.join("background")).unwrap();
    std::fs::write(root.join("wallpaper-changed"), b"").unwrap();
    delivered(cx, &root.join("wallpaper-changed"));
    cx.run_until_parked();
    cx.executor().advance_clock(QUIET_PERIOD * 2);
    cx.run_until_parked();
    assert_eq!(applied.get(), 1, "a wallpaper change applies nothing");
    assert_eq!(generation(cx), read_so_far, "and reads nothing");

    std::fs::write(root.join(NAME_FILE), "white\n").unwrap();
    std::fs::write(root.join("rewritten"), b"").unwrap();
    delivered(cx, &root.join("rewritten"));
    cx.executor().advance_clock(QUIET_PERIOD);
    cx.run_until_parked();
    assert_eq!(generation(cx), read_so_far + 1, "the rewrite is read");
    assert_eq!(applied.get(), 1, "the same theme applies nothing");

    switch(&root, LATTE, "catppuccin-latte", "switched-again");
    delivered(cx, &root.join("switched-again"));
    cx.executor().advance_clock(QUIET_PERIOD);
    cx.run_until_parked();
    assert_eq!(applied.get(), 2, "the next switch applies once more");
    assert_eq!(cx.read(crate::appearance::palette), mapped(LATTE).palette);

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.choose_theme(ThemeSelection::BuiltIn(ThemeChoice::Nord), window, cx)
        })
    });
    cx.run_until_parked();
    assert!(cx.read(|cx| matches!(cx.global::<Follower>().watch, Watch::Off)));
}

/// The watch's state, by name.
fn watch_state(cx: &mut VisualTestContext) -> &'static str {
    cx.read(|cx| match cx.global::<Follower>().watch {
        Watch::Off => "off",
        Watch::Starting => "starting",
        Watch::On(_) => "on",
        Watch::Failed => "failed",
    })
}

/// Record every palette applied from now on.
fn applications(cx: &mut VisualTestContext) -> Rc<std::cell::RefCell<Vec<Palette>>> {
    let applied = Rc::<std::cell::RefCell<Vec<Palette>>>::default();
    let record = applied.clone();
    cx.update(|_, cx| {
        cx.observe_global::<crate::appearance::GlobalPalette>(move |cx| {
            record.borrow_mut().push(crate::appearance::palette(cx))
        })
        .detach()
    });
    applied
}

fn choose(app: &Entity<crate::GitTurtle>, cx: &mut VisualTestContext, theme: ThemeSelection) {
    cx.update(|window, cx| app.update(cx, |app, cx| app.choose_theme(theme, window, cx)));
}

/// While Settings is open, the card follows the desktop even when another theme is
/// selected: a switch updates its caption and miniature once the writes settle and
/// applies nothing. Closing Settings stops the watch unless the Omarchy theme is
/// selected, which keeps it.
#[gpui::test]
fn open_settings_keep_an_unselected_card_current(cx: &mut TestAppContext) {
    crate::local_refresh::require_native_watch();
    let fixture = tempfile::tempdir().unwrap();
    let root = current(fixture.path(), TOKYO_NIGHT, "tokyo-night");
    cx.update(|cx| drop(install(Some(root.clone()), cx)));
    let (app, cx) = open_app(cx);
    cx.run_until_parked();
    assert_eq!(
        watch_state(cx),
        "off",
        "nothing watches while Settings is closed"
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
    cx.run_until_parked();
    assert_eq!(watch_state(cx), "on", "Settings shows the card");
    let applied = applications(cx);
    let before = cx.read(|cx| {
        cx.try_global::<crate::appearance::GlobalPalette>()
            .map(|p| p.0)
    });

    switch(&root, WHITE, "white", "switched");
    delivered(cx, &root.join("switched"));
    cx.run_until_parked();
    let shown = |cx: &mut VisualTestContext| {
        cx.read(|cx| {
            let miniature = app
                .read(cx)
                .theme_preview_body(ThemeSelection::Omarchy)
                .read(cx)
                .palette();
            (card(cx).unwrap().description, miniature)
        })
    };
    assert_eq!(
        shown(cx),
        ("Follows Tokyo Night".into(), mapped(TOKYO_NIGHT).palette),
        "nothing is read before the writes settle"
    );
    cx.executor().advance_clock(QUIET_PERIOD);
    cx.run_until_parked();
    assert_eq!(shown(cx), ("Follows White".into(), mapped(WHITE).palette));
    assert!(
        applied.borrow().is_empty(),
        "an unselected card applies nothing"
    );
    assert_eq!(
        cx.read(|cx| cx
            .try_global::<crate::appearance::GlobalPalette>()
            .map(|p| p.0)),
        before
    );

    let close = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.return_from_page(window, cx)));
        cx.run_until_parked();
    };
    close(cx);
    assert_eq!(watch_state(cx), "off", "closing Settings stops the watch");

    cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
    cx.run_until_parked();
    choose(&app, cx, ThemeSelection::Omarchy);
    cx.run_until_parked();
    assert_eq!(*applied.borrow(), vec![mapped(WHITE).palette]);
    close(cx);
    assert_eq!(watch_state(cx), "on", "a selected theme stays watched");
}

/// With Settings open and another theme selected, a read that lands while `theme/` is
/// gone (a switch pausing longer than the quiet period between removing it and moving the
/// next one in) withdraws the card but keeps the watch, so the theme coming back offers
/// the card again, current, without a focus return, and applies nothing. Closing
/// Settings while the card is withdrawn drops the watch.
#[gpui::test]
fn open_settings_keep_watching_while_the_theme_is_gone(cx: &mut TestAppContext) {
    crate::local_refresh::require_native_watch();
    let fixture = tempfile::tempdir().unwrap();
    let root = current(fixture.path(), TOKYO_NIGHT, "tokyo-night");
    cx.update(|cx| drop(install(Some(root.clone()), cx)));
    let (app, cx) = open_app(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
    cx.run_until_parked();
    assert_eq!(watch_state(cx), "on");
    let applied = applications(cx);
    let offered = |cx: &mut VisualTestContext| {
        let drawn = crate::settings::page_shows(cx, "settings-theme-omarchy");
        (cx.read(|cx| card(cx).unwrap().offered), drawn)
    };
    assert_eq!(offered(cx), (true, true));
    let remove = |cx: &mut VisualTestContext, sentinel: &str| {
        std::fs::remove_dir_all(root.join(THEME_DIRECTORY)).unwrap();
        std::fs::write(root.join(sentinel), b"").unwrap();
        delivered(cx, &root.join(sentinel));
        cx.executor().advance_clock(QUIET_PERIOD);
        cx.run_until_parked();
    };

    remove(cx, "removed");
    assert_eq!(offered(cx), (false, false), "no colors.toml, no card");
    assert_eq!(watch_state(cx), "on", "open Settings keeps watching");

    let next = root.join("next-theme");
    std::fs::create_dir_all(next.join("backgrounds")).unwrap();
    std::fs::write(next.join(COLORS_FILE), WHITE).unwrap();
    std::fs::rename(&next, root.join(THEME_DIRECTORY)).unwrap();
    std::fs::write(root.join(NAME_FILE), "white\n").unwrap();
    std::fs::write(root.join("moved"), b"").unwrap();
    delivered(cx, &root.join("moved"));
    cx.executor().advance_clock(QUIET_PERIOD);
    cx.run_until_parked();
    assert_eq!(offered(cx), (true, true), "the card is back");
    let miniature = cx.read(|cx| {
        app.read(cx)
            .theme_preview_body(ThemeSelection::Omarchy)
            .read(cx)
            .palette()
    });
    assert_eq!(
        (cx.read(|cx| card(cx).unwrap().description), miniature),
        ("Follows White".into(), mapped(WHITE).palette)
    );
    assert!(
        applied.borrow().is_empty(),
        "an unselected card applies nothing"
    );

    remove(cx, "removed-again");
    assert_eq!(watch_state(cx), "on");
    cx.update(|window, cx| app.update(cx, |app, cx| app.return_from_page(window, cx)));
    cx.run_until_parked();
    assert_eq!(watch_state(cx), "off", "closing Settings drops the watch");
}

/// Choosing the card reads `current/` first: after a switch nothing saw (Settings
/// closed, no focus return), the card still shows the old theme, and the choice applies
/// the new one once, when its read lands, never the stale one. Chosen again while that
/// reading is current, it applies exactly once more.
#[gpui::test]
fn choosing_the_card_applies_what_its_read_finds_once(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let root = current(fixture.path(), TOKYO_NIGHT, "tokyo-night");
    cx.update(|cx| drop(install(Some(root.clone()), cx)));
    let (app, cx) = open_app(cx);
    cx.run_until_parked();
    switch(&root, WHITE, "white", "switched");
    cx.run_until_parked();
    assert_eq!(watch_state(cx), "off");
    assert_eq!(
        cx.read(|cx| card(cx).unwrap().description),
        "Follows Tokyo Night",
        "the card has not seen the switch"
    );
    let applied = applications(cx);

    choose(&app, cx, ThemeSelection::Omarchy);
    assert!(
        applied.borrow().is_empty(),
        "nothing applies before the read"
    );
    cx.run_until_parked();
    assert_eq!(*applied.borrow(), vec![mapped(WHITE).palette]);
    assert_eq!(cx.read(|cx| card(cx).unwrap().description), "Follows White");

    let nord = ThemeChoice::Nord;
    choose(&app, cx, ThemeSelection::BuiltIn(nord));
    cx.run_until_parked();
    choose(&app, cx, ThemeSelection::Omarchy);
    cx.run_until_parked();
    assert_eq!(
        *applied.borrow(),
        vec![mapped(WHITE).palette, nord.palette(), mapped(WHITE).palette]
    );
}

/// A read slower than the choice's 100 ms wait, here one that joins a switch whose
/// writes are still settling, lets the cached palette apply at the wait's end, and the
/// read's own palette applies when it lands.
#[gpui::test]
fn a_slow_read_applies_the_cached_palette_then_the_new_one(cx: &mut TestAppContext) {
    crate::local_refresh::require_native_watch();
    let fixture = tempfile::tempdir().unwrap();
    let root = current(fixture.path(), TOKYO_NIGHT, "tokyo-night");
    cx.update(|cx| drop(install(Some(root.clone()), cx)));
    let (app, cx) = open_app(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
    cx.run_until_parked();
    assert_eq!(watch_state(cx), "on");
    let applied = applications(cx);

    switch(&root, WHITE, "white", "switched");
    delivered(cx, &root.join("switched"));
    cx.run_until_parked();
    choose(&app, cx, ThemeSelection::Omarchy);
    cx.run_until_parked();
    assert!(
        applied.borrow().is_empty(),
        "the read waits for the writes to settle"
    );
    cx.executor()
        .advance_clock(crate::settings::OMARCHY_CHOICE_WAIT);
    cx.run_until_parked();
    assert_eq!(*applied.borrow(), vec![mapped(TOKYO_NIGHT).palette]);
    cx.executor().advance_clock(QUIET_PERIOD);
    cx.run_until_parked();
    assert_eq!(
        *applied.borrow(),
        vec![mapped(TOKYO_NIGHT).palette, mapped(WHITE).palette]
    );
}

/// Launch waits for the first read only when it will apply it; with another theme
/// selected the read still runs and offers the card.
#[gpui::test]
fn launch_waits_only_for_a_selected_theme(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let root = current(fixture.path(), TOKYO_NIGHT, "tokyo-night");
    let unselected = cx.update(|cx| start_at(Some(root.clone()), false, cx));
    assert!(unselected.0.is_none());
    cx.run_until_parked();
    assert!(cx.read(|cx| card(cx).unwrap().offered));
    let selected = cx.update(|cx| start_at(Some(root), true, cx));
    assert!(selected.0.is_some());
}

/// With the Omarchy theme stored, launch applies the stored selection before its read
/// lands (the default palette) and waits for the read; one that beats the wait is applied
/// by the window's first take of it, deferred from `GitTurtle::new`, before opening the
/// window returns to the event loop. The draw `open_window` makes first is never
/// presented: that application marks the window dirty, so the first frame the platform
/// requests draws again, in the Omarchy palette, before it presents. That first take is
/// not a switch, so `omarchy_apply_frame_ms` does not print for it.
#[gpui::test]
fn a_launch_read_applies_before_the_first_frame(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let root = current(fixture.path(), TOKYO_NIGHT, "tokyo-night");
    cx.executor().allow_parking();
    crate::views::tests::init_app(cx);
    cx.update(|cx| {
        crate::theme_editor::init(cx);
    });
    let mut preferences = crate::Preferences::default();
    preferences.settings.theme = ThemeSelection::Omarchy;
    let applied = |cx: &mut TestAppContext| cx.read(crate::appearance::palette);
    let initial = cx.update(|cx| start_at(Some(root), true, cx));
    assert!(initial.0.is_some(), "launch waits for this read");
    cx.update(|cx| {
        preferences
            .settings
            .effective_theme(cx, &preferences.custom_themes)
            .apply(None, cx)
    });
    let before = applied(cx);
    assert_ne!(before, mapped(TOKYO_NIGHT).palette);
    cx.run_until_parked();
    assert_eq!(
        cx.read(|cx| card(cx).unwrap().description),
        "Follows Tokyo Night"
    );
    assert_eq!(applied(cx), before, "no window has applied the read yet");

    cx.update(|cx| {
        cx.open_window(Default::default(), |window, cx| {
            let app = cx.new(|cx| {
                crate::GitTurtle::new(
                    None,
                    preferences,
                    crate::repository_tabs::Session::default(),
                    crate::activity::State::default(),
                    crate::recovery_drafts::State::default(),
                    window,
                    cx,
                )
            });
            cx.new(|cx| gpui_kit::component::Root::new(app, window, cx))
        })
        .unwrap();
    });
    assert_eq!(applied(cx), mapped(TOKYO_NIGHT).palette);
}

/// When `current/` and its parent directory are moved aside (as a full state migration
/// does), the watch marks failed on loss, and the next focus return watches the recreated
/// directory and follows switches again.
#[gpui::test]
fn a_lost_directory_is_read_and_watched_again_on_focus_return(cx: &mut TestAppContext) {
    crate::local_refresh::require_native_watch();
    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    let parent = fixture.path().join("omarchy");
    std::fs::create_dir_all(&parent).unwrap();
    let root = current(&parent, TOKYO_NIGHT, "tokyo-night");
    cx.update(|cx| {
        drop(install(Some(root.clone()), cx));
        follow(true, cx);
    });
    cx.run_until_parked();
    let watch_on =
        |cx: &TestAppContext| cx.read(|cx| matches!(cx.global::<Follower>().watch, Watch::On(_)));
    assert!(watch_on(cx));
    let caption = |cx: &TestAppContext| cx.read(|cx| card(cx).unwrap().description);
    assert_eq!(caption(cx), "Follows Tokyo Night");

    std::fs::rename(&root, parent.join("current.old")).unwrap();
    std::fs::rename(&parent, fixture.path().join("omarchy.old")).unwrap();
    delivered(cx, &root);
    delivered(cx, &parent);
    cx.run_until_parked();
    cx.executor().advance_clock(QUIET_PERIOD);
    cx.run_until_parked();
    assert!(cx.read(|cx| matches!(cx.global::<Follower>().watch, Watch::Failed)));
    assert_eq!(caption(cx), "Keeping Tokyo Night");

    std::fs::create_dir_all(&parent).unwrap();
    current(&parent, WHITE, "white");
    cx.update(refresh);
    cx.run_until_parked();
    assert!(watch_on(cx), "focus return watches the new directory");
    assert_eq!(caption(cx), "Follows White");
    switch(&root, LATTE, "catppuccin-latte", "switched");
    delivered(cx, &root.join("switched"));
    cx.executor().advance_clock(QUIET_PERIOD);
    cx.run_until_parked();
    assert_eq!(caption(cx), "Follows Catppuccin Latte");
}

/// Watching the parent `omarchy/` directory keeps live reload working across atomic
/// `current/` directory/symlink swaps and late creation of `current/` without requiring a
/// window focus return.
#[gpui::test]
fn parent_watch_recovers_atomic_current_replacement_and_late_creation(cx: &mut TestAppContext) {
    crate::local_refresh::require_native_watch();
    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    let parent = fixture.path().join("omarchy");
    std::fs::create_dir_all(&parent).unwrap();
    let root = parent.join("current");

    // Start before `current/` exists: parent watch attaches immediately.
    cx.update(|cx| {
        drop(install(Some(root.clone()), cx));
        follow(true, cx);
    });
    cx.run_until_parked();
    assert!(cx.read(|cx| matches!(cx.global::<Follower>().watch, Watch::On(_))));

    // Late-created `current/` is detected via the parent watch and reattaches `current/`.
    current(&parent, TOKYO_NIGHT, "tokyo-night");
    delivered(cx, &root);
    cx.executor().advance_clock(QUIET_PERIOD);
    cx.run_until_parked();
    let caption = |cx: &TestAppContext| cx.read(|cx| card(cx).unwrap().description);
    assert_eq!(caption(cx), "Follows Tokyo Night");

    // Atomic replacement of `current/` (rename old aside, move new directory in) recovers
    // live reload without focus return and continues following switches inside `current/`.
    cx.read(|cx| cx.global::<Follower>().delivered.lock().unwrap().clear());
    let staged = parent.join("current.next");
    std::fs::create_dir_all(staged.join(THEME_DIRECTORY)).unwrap();
    std::fs::write(staged.join(THEME_DIRECTORY).join(COLORS_FILE), WHITE).unwrap();
    std::fs::write(staged.join(NAME_FILE), "white\n").unwrap();
    std::fs::rename(&root, parent.join("current.prev")).unwrap();
    std::fs::rename(&staged, &root).unwrap();
    let sentinel = parent.join("swap-done");
    std::fs::write(&sentinel, b"1").unwrap();
    delivered(cx, &sentinel);
    cx.executor().advance_clock(QUIET_PERIOD);
    cx.run_until_parked();
    assert_eq!(caption(cx), "Follows White");

    switch(&root, LATTE, "catppuccin-latte", "switched-after-swap");
    delivered(cx, &root.join("switched-after-swap"));
    cx.executor().advance_clock(QUIET_PERIOD);
    cx.run_until_parked();
    assert_eq!(caption(cx), "Follows Catppuccin Latte");
}

/// A window regaining focus between `omarchy-theme-set` removing `theme/` and moving the
/// next one into place joins the settling writes instead of reading the half-done
/// switch: the switch still applies once, and the card never says the theme is gone.
#[gpui::test]
fn a_focus_return_mid_switch_joins_the_settling_writes(cx: &mut TestAppContext) {
    crate::local_refresh::require_native_watch();
    let fixture = tempfile::tempdir().unwrap();
    let root = current(fixture.path(), TOKYO_NIGHT, "tokyo-night");
    cx.update(|cx| drop(install(Some(root.clone()), cx)));
    let (app, cx) = open_app(cx);
    cx.run_until_parked();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.choose_theme(ThemeSelection::Omarchy, window, cx)
        })
    });
    cx.run_until_parked();
    assert_eq!(
        cx.read(crate::appearance::palette),
        mapped(TOKYO_NIGHT).palette
    );
    let applied = Rc::new(Cell::new(0));
    let captions = Rc::new(std::cell::RefCell::new(Vec::new()));
    let (count, seen) = (applied.clone(), captions.clone());
    cx.update(|_, cx| {
        cx.observe_global::<crate::appearance::GlobalPalette>(move |_| count.set(count.get() + 1))
            .detach();
        cx.observe_global::<Omarchy>(move |cx| seen.borrow_mut().push(card(cx).unwrap().status))
            .detach();
    });

    let next = root.join("next-theme");
    std::fs::create_dir(&next).unwrap();
    std::fs::write(next.join(COLORS_FILE), WHITE).unwrap();
    std::fs::remove_dir_all(root.join(THEME_DIRECTORY)).unwrap();
    std::fs::write(root.join("removed"), b"").unwrap();
    delivered(cx, &root.join("removed"));
    cx.update(|_, cx| refresh(cx));
    cx.run_until_parked();
    std::fs::rename(&next, root.join(THEME_DIRECTORY)).unwrap();
    std::fs::write(root.join(NAME_FILE), "white\n").unwrap();
    std::fs::write(root.join("moved"), b"").unwrap();
    delivered(cx, &root.join("moved"));
    cx.executor().advance_clock(QUIET_PERIOD);
    cx.run_until_parked();

    assert_eq!(applied.get(), 1, "the switch applies once");
    assert_eq!(cx.read(crate::appearance::palette), mapped(WHITE).palette);
    let captions = captions.borrow();
    assert!(
        captions
            .iter()
            .all(|caption| !caption.starts_with("Unavailable")),
        "{captions:?}"
    );
    assert_eq!(captions.last().map(String::as_str), Some("Follows White"));
}
