pub(crate) use gitturtle_preview_ui::model_view::*;

pub(crate) fn pause(content: Option<&crate::worker::Content>) {
    if let Some(crate::worker::Content::Rich(comparison)) = content {
        pause_comparison(comparison);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::*;
    use ::core::prelude::v1::test;

    #[gpui::test]
    async fn a_focused_models_canvas_keeps_its_ring_while_the_pointer_moves(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let input = b"commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 6\nmodel\nM 100644 inline shape.obj\ndata 32\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n\ndone\n";
        let (_fixture, app, cx) = crate::views::tests::history_window_from(cx, input).await;
        crate::focus_ring::sweep::prepare(&app, cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
        crate::views::tests::settle(&app, cx).await;
        crate::width_walk::frame(cx);
        assert_the_canvas_keeps_its_ring(cx, "model-canvas-1", "Compare");
    }

    /// A model's gestures are a line of phrases, as every "·"-separated hint is: the real
    /// Compare draws them by phrase ([`crate::PhraseLine`]) and reads as the hint does.
    #[gpui::test]
    async fn the_gesture_hint_is_drawn_by_phrase(cx: &mut gpui_kit::TestAppContext) {
        let input = b"commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 6\nmodel\nM 100644 inline shape.obj\ndata 32\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n\ndone\n";
        let (_fixture, app, cx) = crate::views::tests::history_window_from(cx, input).await;
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
        crate::views::tests::settle(&app, cx).await;
        crate::width_walk::frame(cx);
        let read: Vec<String> =
            crate::phrase_tests::drawn_lines(cx, "model-gesture-hint", GESTURE_HINT)
                .into_iter()
                .map(|line| line.text)
                .collect();
        assert_eq!(read.join(" "), GESTURE_HINT);
    }

    /// The animation timeline of a model in Compare, an animated GLB with a
    /// clip chosen, focused from the keyboard keeps its accent ring while the
    /// pointer moves over it and away, as the canvas does: Compare's opener
    /// carries the window's focus ring (`Opener::ringed_by`), which the
    /// timeline asks.
    #[gpui::test]
    async fn a_focused_models_timeline_keeps_its_ring_while_the_pointer_moves(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let glb =
            include_bytes!("../../preview/tests/fixtures/models/glb/workflow/morph-animation.glb");
        let mut input = format!(
            "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 6\nmodel\nM 100644 inline morph.glb\ndata {}\n",
            glb.len()
        )
        .into_bytes();
        input.extend_from_slice(glb);
        input.extend_from_slice(b"\ndone\n");
        let (_fixture, app, cx) = crate::views::tests::history_window_from(cx, &input).await;
        crate::focus_ring::sweep::prepare(&app, cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
        crate::views::tests::settle(&app, cx).await;
        let documents = app.read_with(cx, |app, _| match app.content.as_deref() {
            Some(Content::Rich(comparison)) => [&comparison.old, &comparison.new]
                .into_iter()
                .filter_map(|side| side.model.clone())
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        });
        let (model, partner) = documents.split_first().expect("Compare holds the model");
        playback::choose_clip(model, partner.first(), Some(0));
        app.update(cx, |_, cx| cx.notify());
        crate::width_walk::frame(cx);
        assert_the_canvas_keeps_its_ring(cx, "model-timeline", "Compare's timeline");
    }

    /// The model canvas `selector` names, which `at` draws, focused by a
    /// click draws its plain edge, marked by a key the accent ring, and
    /// keeps the ring while the pointer moves over it and away
    /// ([`crate::focus_ring`]).
    pub(crate) fn assert_the_canvas_keeps_its_ring(
        cx: &mut gpui_kit::VisualTestContext,
        selector: &'static str,
        at: &str,
    ) {
        use gpui_kit::{Modifiers, VisualTestContext};
        let canvas = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{at} draws the model {selector}"));
        let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
        // The colour of the edge the frame paints around the canvas.
        let edge = |cx: &mut VisualTestContext| -> Option<Hsla> {
            cx.update(|window, _| {
                let scale = window.scale_factor();
                let at = |drawn: f32, laid: Pixels| (drawn / scale - f32::from(laid)).abs() < 0.5;
                window
                    .painted_quads()
                    .into_iter()
                    .filter(|quad| {
                        at(quad.bounds.origin.x.0, canvas.origin.x)
                            && at(quad.bounds.origin.y.0, canvas.origin.y)
                            && at(quad.bounds.size.width.0, canvas.size.width)
                            && at(quad.bounds.size.height.0, canvas.size.height)
                            && quad.border_widths.left.0 > 0.
                    })
                    .map(|quad| quad.border_color)
                    .next_back()
            })
        };
        let ringed = |cx: &mut VisualTestContext| {
            edge(cx).is_some_and(|color| {
                [
                    (color.h, accent.h),
                    (color.s, accent.s),
                    (color.l, accent.l),
                ]
                .iter()
                .all(|(a, b)| (a - b).abs() < 0.01)
            })
        };
        assert!(
            !ringed(cx),
            "{at}: an unfocused canvas draws its plain edge"
        );
        // A click focuses the canvas without marking it; a key marks it.
        cx.simulate_click(canvas.center(), Modifiers::none());
        crate::width_walk::frame(cx);
        assert!(
            !ringed(cx),
            "{at}: a click focuses the canvas without its ring"
        );
        cx.simulate_keystrokes("f");
        crate::width_walk::frame(cx);
        assert!(
            ringed(cx),
            "{at}: a key on the focused canvas draws its ring"
        );
        cx.simulate_mouse_move(
            canvas.center() + point(px(9.), px(7.)),
            None,
            Modifiers::none(),
        );
        crate::width_walk::frame(cx);
        cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
        crate::width_walk::frame(cx);
        assert!(
            ringed(cx),
            "{at}: moving the pointer over the canvas and away keeps its ring: {:?}",
            edge(cx)
        );
    }
}
