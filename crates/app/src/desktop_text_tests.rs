//! App-integrated GPUI and file-watch tests for `desktop_text`.

use super::*;
#[cfg(target_os = "linux")]
use crate::appearance::ThemeChoiceExt as _;
#[cfg(target_os = "linux")]
use crate::views::tests::{draw, history_window_from, settle};

#[cfg(target_os = "linux")]
#[test]
fn a_created_directory_is_followed_through_later_rewrites() {
    use futures::channel::mpsc;
    use std::time::Duration;

    crate::local_refresh::require_native_watch();
    let home = tempfile::tempdir().unwrap();
    let (events, mut changes) = mpsc::unbounded();
    let mut watch = UserFontconfigWatch::start(home.path(), events).unwrap();
    assert!(!watch.watching);
    let next = |changes: &mut mpsc::UnboundedReceiver<()>| {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if changes.try_recv().is_ok() {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let settle_watch = |changes: &mut mpsc::UnboundedReceiver<()>| {
        std::thread::sleep(USER_FONTCONFIG_QUIET_PERIOD);
        while changes.try_recv().is_ok() {}
    };

    let fonts = home.path().join("fontconfig/fonts.conf");
    std::fs::create_dir(home.path().join("fontconfig")).unwrap();
    std::fs::write(&fonts, "<fontconfig/>").unwrap();
    assert!(next(&mut changes), "creating fontconfig/ is a change");
    settle_watch(&mut changes);
    watch.arm();
    assert!(watch.watching);

    std::fs::write(&fonts, "<fontconfig></fontconfig>").unwrap();
    assert!(next(&mut changes), "rewriting fonts.conf is a change");
    settle_watch(&mut changes);
    watch.arm();

    std::fs::read(&fonts).unwrap();
    std::thread::sleep(USER_FONTCONFIG_QUIET_PERIOD);
    assert!(changes.try_recv().is_err(), "a read is not");
}

/// A `git fast-import` stream of one commit adding `animation.gif`: two
/// 4 × 4 frames of 10 s each.
#[cfg(target_os = "linux")]
fn gif_commit() -> Vec<u8> {
    use image::{Delay, Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};
    let mut gif = Vec::new();
    {
        let mut encoder = GifEncoder::new(&mut gif);
        for color in [[255, 0, 0, 255], [0, 0, 255, 255]] {
            encoder
                .encode_frame(Frame::from_parts(
                    RgbaImage::from_pixel(4, 4, Rgba(color)),
                    0,
                    0,
                    Delay::from_numer_denom_ms(10_000, 1),
                ))
                .unwrap();
        }
    }
    let mut input = format!(
        "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 9\nanimation\nM 100644 inline animation.gif\ndata {}\n",
        gif.len()
    )
    .into_bytes();
    input.extend_from_slice(&gif);
    input.extend_from_slice(b"\ndone\n");
    input
}

/// The snapshot of a desktop whose GNOME `enable-animations` is off, or on.
#[cfg(target_os = "linux")]
fn reducing_motion(reduce: bool) -> DesktopText {
    Observed {
        enable_animations: Some(!reduce),
        ..Observed::default()
    }
    .resolve(true)
}

/// The desktop's reduced motion, applied as the observer applies a
/// snapshot, pauses a GIF playing in image comparison, and a later
/// snapshot that turns it off leaves the GIF paused until the person
/// presses Play GIF. The GIF's controls carry no selector of their own:
/// Play GIF is the first control of the row just above their note, and
/// whether the GIF plays is read from the fill painted there, which the
/// toggle draws at rest only while it is selected, that is playing.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn the_desktops_reduced_motion_pauses_a_playing_gif_until_play(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::views::tests::{draw, history_window_from, settle};
    use gpui_kit::{Modifiers, Pixels, Point, VisualTestContext, point, px};
    let (_fixture, app, cx) = history_window_from(cx, gif_commit()).await;
    cx.update(|_, cx| {
        use crate::appearance::ThemeChoiceExt as _;
        crate::appearance::ThemeChoice::Midnight.apply(None, cx)
    });
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    // Play GIF's middle: 14 px into its 28 px row, which ends 4 px above
    // the note, and 6 px in from the left edge they share.
    let note = cx
        .debug_bounds("gif-playback-note")
        .expect("the GIF's controls");
    let toggle = point(note.left() + px(6.), note.top() - px(18.));
    // Whether a control-sized quad paints a fill under `at`.
    let filled = |at: Point<Pixels>, cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let (x, y) = (at.x.as_f32() * scale, at.y.as_f32() * scale);
            window.painted_quads().into_iter().any(|quad| {
                let bounds = quad.bounds;
                !quad.background.is_transparent()
                    && bounds.size.height.as_f32() < 40. * scale
                    && (bounds.left().as_f32()..=bounds.right().as_f32()).contains(&x)
                    && (bounds.top().as_f32()..=bounds.bottom().as_f32()).contains(&y)
            })
        })
    };
    // The pointer rests on the image, so the toggle draws its state's
    // fill rather than its hover's.
    let rest = |cx: &mut VisualTestContext| {
        let image = cx.debug_bounds("image-canvas-area").expect("the image");
        cx.simulate_mouse_move(image.center(), None, Modifiers::default());
        draw(cx);
    };
    let press = |cx: &mut VisualTestContext| {
        cx.simulate_click(toggle, Modifiers::default());
        rest(cx);
    };
    let desktop = |reduce: bool, cx: &mut VisualTestContext| {
        cx.update(|_, cx| apply_snapshot(reducing_motion(reduce), cx));
        draw(cx);
    };

    cx.simulate_mouse_move(toggle, None, Modifiers::default());
    draw(cx);
    assert!(
        filled(toggle, cx),
        "hovered, Play GIF at {toggle:?} draws a fill"
    );
    rest(cx);
    assert!(!filled(toggle, cx), "the GIF is paused at first");
    press(cx);
    assert!(filled(toggle, cx), "Play GIF plays");

    desktop(true, cx);
    assert!(cx.read(|cx| cx.reduce_motion()));
    assert!(
        !filled(toggle, cx),
        "while reduced motion is on, the GIF is shown paused"
    );
    desktop(false, cx);
    assert!(!cx.read(|cx| cx.reduce_motion()));
    assert!(
        !filled(toggle, cx),
        "turning reduced motion off resumes nothing"
    );

    press(cx);
    assert!(filled(toggle, cx), "until the person presses Play GIF");
}

/// Until a snapshot has been applied, a window's activation leaves the
/// toolkit's motion policy as it is, so a reduced motion set by hand
/// stays; once the desktop has answered, activation applies its answer
/// again.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn activation_applies_the_desktops_answer_only_once_there_is_one(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::VisualTestContext;
    let (_fixture, _app, cx) = crate::views::tests::history_window(cx).await;
    let reactivate = |cx: &mut VisualTestContext| {
        cx.deactivate_window();
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
    };
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();

    cx.update(|_, cx| cx.set_reduce_motion(true));
    reactivate(cx);
    assert!(
        cx.read(|cx| cx.reduce_motion()),
        "no snapshot yet: activation keeps it"
    );

    cx.update(|_, cx| apply_snapshot(reducing_motion(false), cx));
    cx.update(|_, cx| cx.set_reduce_motion(true));
    reactivate(cx);
    assert!(!cx.read(|cx| cx.reduce_motion()), "the desktop's answer");
}

#[gpui_kit::test]
async fn set_custom_code_font_handles_empty_and_resets_cleanly(cx: &mut gpui_kit::TestAppContext) {
    let (_fixture, _app, cx) = crate::views::tests::history_window(cx).await;
    let baseline = cx.read(|cx| {
        gpui_kit::component::Theme::global(cx)
            .mono_font_family
            .clone()
    });
    cx.update(|_, cx| set_custom_code_font("  ", cx));
    assert_eq!(
        cx.read(|cx| gpui_kit::component::Theme::global(cx)
            .mono_font_family
            .clone()),
        baseline
    );
    cx.update(|_, cx| set_custom_code_font("Nonexistent Font 9999", cx));
    // Clearing always restores the default cleanly.
    cx.update(|_, cx| set_custom_code_font("", cx));
    assert_eq!(
        cx.read(|cx| gpui_kit::component::Theme::global(cx)
            .mono_font_family
            .clone()),
        baseline
    );
}
