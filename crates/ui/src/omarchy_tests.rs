use crate::appearance::omarchy::*;
use gpui_kit::{self as gpui, TestAppContext};
use palette::{
    COLORS_FILE, LIGHT_MARKER, MAX_NAME_FILE_BYTES, NAME_FILE, THEME_DIRECTORY, runs_omarchy,
};
use std::path::{Path, PathBuf};

const TOKYO_NIGHT: &[u8] = include_bytes!("../../app/tests/fixtures/omarchy/tokyo-night.toml");
const WHITE: &[u8] = include_bytes!("../../app/tests/fixtures/omarchy/white.toml");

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

fn create_fifo(path: &Path) {
    let status = std::process::Command::new("mkfifo")
        .arg(path)
        .status()
        .expect("run mkfifo");
    assert!(status.success(), "mkfifo {path:?} exited with {status}");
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
    create_fifo(&colors);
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
    create_fifo(&colors);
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
    if !rustix::process::geteuid().is_root() {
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
