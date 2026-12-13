pub(crate) use gitturtle_history_ui::image_compare::*;

use crate::*;
use std::rc::Rc;

struct AppImageCompareHost {
    owner: WeakEntity<GitTurtle>,
}

impl gitturtle_history_ui::host::ImageCompareHost for AppImageCompareHost {
    fn preview_host(&self, _cx: &App) -> Rc<dyn gitturtle_preview_ui::PreviewHost> {
        Rc::new(crate::system_preview::AppPreviewHost(self.owner.clone()))
    }

    fn set_mode(&self, mode: Mode, cx: &mut App) {
        let _ = self.owner.update(cx, |this, cx| {
            this.set_image_mode(mode);
            cx.notify();
        });
    }

    fn set_zoom(&self, zoom: f32, cx: &mut App) {
        let _ = self.owner.update(cx, |this, cx| {
            this.set_image_zoom(zoom);
            cx.notify();
        });
    }

    fn set_amount(&self, amount: f32, cx: &mut App) {
        let _ = self.owner.update(cx, |this, cx| {
            this.image_comparison.amount = amount;
            cx.notify();
        });
    }

    fn set_drag(&self, drag: Option<Drag>, cx: &mut App) {
        let _ = self.owner.update(cx, |this, cx| {
            this.image_comparison.drag = drag;
            cx.notify();
        });
    }

    fn start_pan_drag(&self, position: Point<Pixels>, cx: &mut App) {
        let _ = self.owner.update(cx, |this, cx| {
            this.image_comparison.drag = Some(Drag::Pan(position, this.image_comparison.pan));
            cx.notify();
        });
    }

    fn set_bounds(&self, bounds: Bounds<Pixels>, cx: &mut App) {
        let _ = self.owner.update(cx, |this, _| {
            this.image_comparison.bounds = bounds;
        });
    }

    fn pan_by(&self, delta: [f32; 2], cx: &mut App) {
        let _ = self.owner.update(cx, |this, cx| {
            this.pan_by(delta);
            cx.notify();
        });
    }

    fn pan_image(&self, requested: [f32; 2], cx: &mut App) {
        let _ = self.owner.update(cx, |this, cx| {
            this.pan_image(requested);
            cx.notify();
        });
    }

    fn pinch_zoom(&self, delta: f32, extent: [f32; 2], cx: &mut App) {
        let _ = self.owner.update(cx, |this, cx| {
            gitturtle_history_ui::image_compare::pinch_zoom_image(
                &mut this.image_comparison,
                &mut this.zoom,
                extent,
                delta,
            );
            cx.notify();
        });
    }

    fn toggle_gif(&self, cx: &mut App) {
        let _ = self.owner.update(cx, |this, cx| {
            let (key, duration, _) = this.gif_context();
            this.image_comparison
                .playback
                .toggle(key, duration, std::time::Instant::now());
            cx.notify();
        });
    }

    fn seek_gif_start(&self, cx: &mut App) {
        let _ = self.owner.update(cx, |this, cx| {
            let (key, _, _) = this.gif_context();
            this.image_comparison.playback.seek(key, 0);
            cx.notify();
        });
    }

    fn step_gif(&self, next: bool, cx: &mut App) {
        let _ = self.owner.update(cx, |this, cx| {
            this.gif_step(next, cx);
        });
    }
}

impl GitTurtle {
    fn image_sides(&self) -> Option<[&worker::ImageSide; 2]> {
        match self.content.as_deref() {
            Some(Content::Images { old, new }) => Some([old, new]),
            _ => None,
        }
    }

    fn gif_context(
        &self,
    ) -> (
        gif_playback::SourceKey,
        u64,
        Option<Arc<gif_playback::Timeline>>,
    ) {
        gitturtle_history_ui::image_compare::gif_context(&self.images, self.image_sides())
    }

    pub(super) fn apply_motion_preferences(&mut self, cx: &App) {
        gitturtle_history_ui::image_compare::apply_motion_preferences(
            &mut self.image_comparison,
            cx,
        );
    }

    fn gif_step(&mut self, next: bool, cx: &mut Context<Self>) {
        let sides = match self.content.as_deref() {
            Some(Content::Images { old, new }) => Some([old.as_ref(), new.as_ref()]),
            _ => None,
        };
        gitturtle_history_ui::image_compare::gif_step(
            &mut self.image_comparison,
            &self.images,
            sides,
            next,
        );
        cx.notify();
    }

    fn image_geometry(&self) -> Geometry {
        gitturtle_history_ui::image_compare::image_geometry_of(self.image_sides())
    }

    pub(super) fn move_image_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.page != AppPage::Repository
            || !matches!(self.content.as_deref(), Some(Content::Images { .. }))
        {
            self.end_image_drag();
            return;
        }
        let Some(drag) = self.image_comparison.drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.image_comparison.drag = None;
            return;
        }
        match drag {
            Drag::Wipe => {
                self.image_comparison.amount =
                    (f32::from(event.position.x - self.image_comparison.bounds.origin.x)
                        / f32::from(self.image_comparison.bounds.size.width).max(1.))
                    .clamp(0., 1.)
            }
            Drag::Pan(start, offset) => {
                let delta = event.position - start;
                self.pan_image([
                    offset[0] + f32::from(delta.x),
                    offset[1] + f32::from(delta.y),
                ]);
            }
        }
        cx.notify();
    }

    pub(super) fn end_image_drag(&mut self) {
        self.image_comparison.drag = None;
    }

    /// Shows the comparison in `mode`, from the start of its pan.
    pub(super) fn set_image_mode(&mut self, mode: Mode) {
        gitturtle_history_ui::image_compare::set_image_mode(&mut self.image_comparison, mode);
    }

    /// Shows the comparison at `zoom` (0 fits it), from the start of its pan.
    pub(super) fn set_image_zoom(&mut self, zoom: f32) {
        gitturtle_history_ui::image_compare::set_image_zoom(
            &mut self.image_comparison,
            &mut self.zoom,
            zoom,
        );
    }

    /// Sets the overlay's opacity or the wipe's width, for a test.
    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn set_image_amount(&mut self, amount: f32) {
        self.image_comparison.amount = amount;
    }

    /// How far the images are panned, for a test.
    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn image_pan(&self) -> [f32; 2] {
        self.image_comparison.pan
    }

    /// Moves the zoomed images by `delta`, as a pan control does.
    fn pan_by(&mut self, delta: [f32; 2]) {
        let extent = self.image_geometry().extent;
        gitturtle_history_ui::image_compare::pan_by(
            &mut self.image_comparison,
            self.zoom,
            extent,
            delta,
        );
    }

    fn pan_image(&mut self, requested: [f32; 2]) {
        let extent = self.image_geometry().extent;
        gitturtle_history_ui::image_compare::pan_image(
            &mut self.image_comparison,
            self.zoom,
            extent,
            requested,
        );
    }

    pub(super) fn render_image_comparison(
        &self,
        old: &worker::ImageSide,
        new: &worker::ImageSide,
        width: Pixels,
        footer: Option<crate::views::CompareFooter>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected_file = self
            .selected_file
            .and_then(|selected| self.files.get(selected));
        let side_paths = [
            selected_file.and_then(|file| file.old_path.as_deref()),
            selected_file.and_then(|file| file.new_path.as_deref()),
        ];
        let view = gitturtle_history_ui::host::ImageCompareView {
            old,
            new,
            side_paths,
            images: &self.images,
            state: &self.image_comparison,
            zoom: self.zoom,
            quick_source: self.is_quick_source(),
            preview_showing: self.preview_showing,
            quick_source_image_holds: self.quick_source_image_holds(),
            quick_source_reason: self.quick_source_reason(),
            source_focus: self.source_focus.clone(),
        };
        let host: Rc<dyn gitturtle_history_ui::host::ImageCompareHost> =
            Rc::new(AppImageCompareHost {
                owner: cx.entity().downgrade(),
            });
        gitturtle_history_ui::image_compare::render_image_comparison(
            view, host, width, footer, window, cx,
        )
    }
}

#[cfg(test)]
pub(crate) mod note_tests {
    pub(crate) use gitturtle_ui::text_layout::WRAPPED;
}

/// Rendered regressions of an image comparison's toolbar and captions.
#[cfg(all(test, target_os = "linux"))]
#[cfg(test)]
mod render_tests {
    use super::{
        MODE_GROUP, MODE_MENU, MODES, PAN_MENU, WIDEST_ZOOM, ZOOM_MENU_WIDTH_LABELS, ZOOMS,
        group_width, menu_width, widest_menu,
    };
    use crate::views::tests::{draw, history_window_from, settle};
    use crate::*;
    use core::prelude::v1::test;
    use std::rc::Rc;

    /// The text sizes and windows each comparison is drawn at.
    const SIZES: [(u8, f32, f32); 4] = [
        (13, 461., 490.),
        (18, 461., 490.),
        (13, 1000., 680.),
        (18, 1000., 680.),
    ];

    /// A `git fast-import` stream of one commit per step on `main`, oldest
    /// first, each writing `image.png` with its bytes or, without, deleting
    /// it.
    fn image_commits(steps: &[Option<&[u8]>]) -> Vec<u8> {
        let mut input = Vec::new();
        for (index, step) in steps.iter().enumerate() {
            let message = format!("step {index}");
            input.extend_from_slice(
                format!(
                    "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata {}\n{message}\n",
                    1_700_000_000 + index,
                    message.len(),
                )
                .as_bytes(),
            );
            match step {
                Some(bytes) => {
                    input.extend_from_slice(
                        format!("M 100644 inline image.png\ndata {}\n", bytes.len()).as_bytes(),
                    );
                    input.extend_from_slice(bytes);
                    input.push(b'\n');
                }
                None => input.extend_from_slice(b"D image.png\n"),
            }
        }
        input.extend_from_slice(b"done\n");
        input
    }

    /// Where a comparison draws its toolbar's modes and zooms, each side's
    /// open control, the toolbar and the image.
    struct Drawn {
        modes: Bounds<Pixels>,
        zooms: Bounds<Pixels>,
        /// Whether the modes and the zooms are each one menu.
        menus: bool,
        opens: [Option<Bounds<Pixels>>; 2],
        toolbar: Bounds<Pixels>,
        image: Bounds<Pixels>,
    }

    /// The comparison of `image.png` in the last commit `steps` write, as
    /// drawn at each of [`SIZES`], in Midnight.
    async fn drawn(cx: &mut TestAppContext, steps: &[Option<&[u8]>]) -> Vec<Drawn> {
        drawn_with(cx, steps, |_, _| {}).await
    }

    /// [`drawn`], with `edit` applied once the comparison is shown.
    async fn drawn_with(
        cx: &mut TestAppContext,
        steps: &[Option<&[u8]>],
        edit: impl Fn(&Entity<GitTurtle>, &mut VisualTestContext),
    ) -> Vec<Drawn> {
        let (_fixture, app, cx) = history_window_from(cx, image_commits(steps)).await;
        cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
        settle(&app, cx).await;
        edit(&app, cx);
        let bounds = |cx: &mut VisualTestContext, selectors: &[&'static str]| {
            selectors
                .iter()
                .find_map(|selector| cx.debug_bounds(selector))
                .unwrap_or_else(|| panic!("one of {selectors:?} is drawn"))
        };
        let mut drawn = Vec::new();
        for (text, width, height) in SIZES {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            drawn.push(Drawn {
                modes: bounds(cx, &["image-modes", "image-mode-menu"]),
                zooms: bounds(cx, &["image-zooms", "image-zoom-menu"]),
                menus: cx.debug_bounds("image-mode-menu").is_some()
                    && cx.debug_bounds("image-zoom-menu").is_some(),
                opens: [
                    cx.debug_bounds("image-system-preview-0"),
                    cx.debug_bounds("image-system-preview-1"),
                ],
                toolbar: bounds(cx, &["image-toolbar"]),
                image: bounds(cx, &["image-canvas-area"]),
            });
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
        drawn
    }

    /// An added or a deleted image offers one side's open control, which
    /// takes the place a changed image gives both. Chosen from the present
    /// side's caption alone, an added image's After control stayed beside
    /// its name at 18 pt in a 461 × 490 window, while the zoom menu, as wide
    /// as its widest choice, stood alone on a toolbar row beneath the modes.
    /// At 13 and 18 pt in 461 × 490 and 1000 × 680 windows, a zoom control
    /// on a row of its own shares it with the open control, which stands
    /// where the changed image's control of its side does: on the zooms' row
    /// at the toolbar's trailing edge, or after its side's name. The zooms
    /// keep their row, the toolbar its height, and the image's box is no
    /// lower or shorter than the changed image's.
    #[gpui::test]
    async fn an_added_or_deleted_image_s_open_control_stands_where_a_changed_one_s_do(
        cx: &mut TestAppContext,
    ) {
        let png = |text: &[u8]| crate::system_preview::tests::png(Some(text));
        let (before, after) = (png(b"before"), png(b"after"));
        let changed = drawn(cx, &[Some(&before), Some(&after)]).await;
        let slack = px(0.5);
        let level =
            |a: Bounds<Pixels>, b: Bounds<Pixels>| (a.center().y - b.center().y).abs() <= slack;
        for (what, present, steps) in [
            ("added", 1, vec![Some(after.as_slice())]),
            ("deleted", 0, vec![Some(before.as_slice()), None]),
        ] {
            let one = drawn(cx, &steps).await;
            for (((text, width, height), one), changed) in SIZES.iter().zip(&one).zip(&changed) {
                let at = format!("{what} at {text} pt in {width} × {height}");
                let control = one.opens[present]
                    .unwrap_or_else(|| panic!("{at}: the present side offers its control"));
                assert!(
                    one.opens[1 - present].is_none(),
                    "{at}: the absent side offers none"
                );
                if !level(one.zooms, one.modes) {
                    assert!(
                        level(control, one.zooms),
                        "{at}: the zooms {:?} take a row of their own beneath the modes {:?}, which the open control {control:?} leaves them alone on",
                        one.zooms,
                        one.modes
                    );
                }
                let theirs = changed.opens[present].expect("a changed image offers both");
                let in_toolbar = changed.toolbar.contains(&theirs.center());
                assert!(
                    one.toolbar.contains(&control.center()) == in_toolbar
                        && (control.top() - theirs.top()).abs() <= slack,
                    "{at}: the control {control:?} stands where the changed image's {theirs:?} does"
                );
                let edge = if in_toolbar {
                    // The toolbar's trailing control ends at its edge.
                    let trailing = changed.opens[1].expect("a changed image offers both");
                    (control.right() - trailing.right()).abs()
                } else {
                    (control.left() - theirs.left()).abs()
                };
                assert!(
                    edge <= slack,
                    "{at}: the control {control:?} keeps the changed image's edge ({theirs:?})"
                );
                assert!(
                    (one.zooms.top() - changed.zooms.top()).abs() <= slack
                        && (one.toolbar.size.height - changed.toolbar.size.height).abs() <= slack,
                    "{at}: the zooms {:?} and the toolbar {:?} stay as the changed image draws them ({:?}, {:?})",
                    one.zooms,
                    one.toolbar,
                    changed.zooms,
                    changed.toolbar
                );
                assert!(
                    one.image.top() <= changed.image.top() + slack
                        && one.image.size.height >= changed.image.size.height - slack,
                    "{at}: the image's box {:?} is no lower or shorter than the changed image's {:?}",
                    one.image,
                    changed.image
                );
            }
        }
    }

    /// Where the zoom menu leads a row of its own beneath the mode menu, as
    /// at 18 pt in a 461 × 490 window, it gives its inset back to the
    /// toolbar's padding as the mode menu does, so "Fit" starts where "Side
    /// by side" and the captions' names do: it started 8 px further in. For
    /// an added, a deleted and a changed image at 13 and 18 pt in 461 × 490
    /// and 1000 × 680 windows, a zoom menu on a row beneath the mode menu
    /// starts at the mode menu's left edge, each label one inset inside it,
    /// and the walk meets one at 18 pt in 461 × 490 for each image.
    #[gpui::test]
    async fn a_zoom_menu_leading_a_row_starts_where_the_mode_menu_does(cx: &mut TestAppContext) {
        let png = |text: &[u8]| crate::system_preview::tests::png(Some(text));
        let (before, after) = (png(b"before"), png(b"after"));
        let slack = px(0.5);
        for (what, steps) in [
            ("added", vec![Some(after.as_slice())]),
            ("deleted", vec![Some(before.as_slice()), None]),
            (
                "changed",
                vec![Some(before.as_slice()), Some(after.as_slice())],
            ),
        ] {
            let mut met = false;
            for ((text, width, height), drawn) in SIZES.iter().zip(drawn(cx, &steps).await) {
                if !(drawn.menus && drawn.zooms.top() >= drawn.modes.bottom()) {
                    continue;
                }
                met |= *text == 18 && *width == 461.;
                assert!(
                    (drawn.zooms.left() - drawn.modes.left()).abs() <= slack,
                    "{what} at {text} pt in {width} × {height}: the zoom menu {:?} leads its row where the mode menu {:?} starts",
                    drawn.zooms,
                    drawn.modes
                );
            }
            assert!(
                met,
                "{what}: at 18 pt in 461 × 490 the zoom menu leads a row of its own"
            );
        }
    }

    /// Beside the mode menu the zoom menu keeps the toolbar's gap, and on a
    /// row of its own it starts where the mode menu does. Predicted from the
    /// widths alone, it gave its inset back on a row it shared, half a pixel
    /// from the mode menu, its ring over the mode menu's, at 13 pt in 478.5
    /// and 478.75 px windows and at 18 pt in 662.5 and 662.75 px ones. At 13
    /// and 18 pt a changed image is walked in 1/16 px steps through the
    /// windows whose toolbar is within a pixel and a half of holding the mode
    /// menu, the gap and the zoom menu as `ToolbarWidths` measures them,
    /// meeting both.
    #[gpui::test]
    async fn the_zoom_menu_keeps_the_gap_beside_the_modes_and_their_edge_beneath(
        cx: &mut TestAppContext,
    ) {
        let png = |text: &[u8]| crate::system_preview::tests::png(Some(text));
        let (before, after) = (png(b"before"), png(b"after"));
        let input = image_commits(&[Some(&before), Some(&after)]);
        let (_fixture, app, cx) = history_window_from(cx, input).await;
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
        settle(&app, cx).await;
        let slack = px(0.5);
        for text in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            // The mode menu, given its inset back, the gap and the zoom menu
            // at its widest, as the toolbar measures them.
            let (gap, rem, row) = cx.update(|window, _| {
                let gap = window.rem_size() * 0.5;
                let inset = appearance::ui_size(crate::ICON_INSET);
                let mode = widest_menu(&MODES.map(|(_, name)| name), &MODE_MENU, window);
                let zoom = widest_menu(&ZOOM_MENU_WIDTH_LABELS, &WIDEST_ZOOM, window);
                (gap, window.rem_size(), mode - inset + gap + zoom)
            });
            let room = |width: f32, cx: &mut VisualTestContext| {
                cx.simulate_resize(size(px(width), px(490.)));
                draw(cx);
                let toolbar = cx.debug_bounds("image-toolbar").expect("the toolbar");
                toolbar.size.width - rem * 1.5
            };
            // The first whole window whose toolbar holds that row.
            let mut holds = 400.;
            while room(holds, cx) < row {
                holds += 1.;
                assert!(holds < 1200., "{text} pt: a window holds the row");
            }
            let (mut shared, mut led) = (false, false);
            for step in 0..=56 {
                let width = holds - 2. + step as f32 / 16.;
                cx.simulate_resize(size(px(width), px(490.)));
                draw(cx);
                let at = format!("{text} pt in {width} × 490");
                let (Some(modes), Some(zooms)) = (
                    cx.debug_bounds("image-mode-menu"),
                    cx.debug_bounds("image-zoom-menu"),
                ) else {
                    panic!("{at}: the modes and the zooms are each a menu");
                };
                if zooms.top() < modes.bottom() {
                    shared = true;
                    assert!(
                        (zooms.left() - modes.right() - gap).abs() <= slack,
                        "{at}: beside the mode menu {modes:?}, the zoom menu {zooms:?} keeps the toolbar's {gap:?} gap"
                    );
                } else {
                    led = true;
                    assert!(
                        (zooms.left() - modes.left()).abs() <= slack,
                        "{at}: beneath the mode menu {modes:?}, the zoom menu {zooms:?} starts at its edge"
                    );
                }
            }
            assert!(
                shared && led,
                "{text} pt: about {holds} px the zoom menu shares the modes' row and leads its own"
            );
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }

    /// The zoom menu keeps the modes' row wherever the toolbar holds the
    /// modes, the gap and the zoom menu as they are drawn, each menu as wide
    /// as its widest choice, and takes a row of its own only past that room.
    /// Leading within a pixel of fitting, it took a row of its own at 13 pt
    /// in a 461 × 490 window, where in the bundled interface font the
    /// 157.25 px row fits the toolbar's 157.5 px, and the captions and the
    /// image moved down 34.5 px; sharing the row where it is drawn past the
    /// room, it ended 0.83 px into the toolbar's padding at 13 pt and scale
    /// 1.2, the run measured unrounded. At 13 and 18 pt, at the test
    /// window's scale factor, 2, and at 1.5, 1.25 (as Omarchy sets) and 1.2
    /// (as Hyprland gives a panel it cannot set to 1.25), a changed image's
    /// window is bisected on what its toolbar draws for three widths: the
    /// first whose modes are labelled, and, beside the mode menu and beside
    /// the labelled modes, the first whose zoom menu no longer leads a row
    /// of its own. Each form changes once as the window widens, so each
    /// search checks that its bracket's ends draw the two forms, and around
    /// each width found the walk draws every window a device pixel apart
    /// within 2 px either side and finds each form on its own side. A window
    /// between two device pixels draws the toolbar of the one it rounds to,
    /// halves toward zero: measured at every 1/8 px within 2 px of each of
    /// these widths, the toolbar, the modes and the zoom menu lay out there
    /// as in that window, but for three windows at 13 pt and scale 1.5,
    /// 580.375 to 580.625 px wide, which draw that toolbar whole 29.33 px
    /// lower, where the window a device pixel narrower places it. So a window
    /// per device pixel meets every toolbar a finer walk meets. The run and
    /// the room are read from what is drawn: the modes from where the
    /// toolbar's padding starts them, the mode menu an inset before it, the
    /// gap and the padding on device pixels as layout sets them, and the
    /// zoom menu's width. Where the zoom menu shares the
    /// modes' row it stands the gap after them and ends inside the toolbar's
    /// padding, and the toolbar is one row, as tall as one 8 px wider, so
    /// the captions and the image stay where a wider toolbar has them; where
    /// it leads a row, the run is wider than the room. The walk meets both,
    /// and a shared row within a pixel of its room. Left to the layout,
    /// which breaks the row before it rounds the column to device pixels,
    /// the zoom menu wrapped at 1.5 where the row fit. Where the modes are
    /// labelled they end inside the toolbar's padding: chosen from their
    /// width and the room unrounded, they ran 1.17 px into it at 13 pt and
    /// scale 1.2.
    #[gpui::test]
    async fn the_zoom_menu_keeps_the_modes_row_wherever_the_row_fits(cx: &mut TestAppContext) {
        let png = |text: &[u8]| crate::system_preview::tests::png(Some(text));
        let (before, after) = (png(b"before"), png(b"after"));
        let input = image_commits(&[Some(&before), Some(&after)]);
        let (_fixture, app, cx) = history_window_from(cx, input).await;
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
        settle(&app, cx).await;
        // What layout draws lies on device pixels, so it matches to a hair.
        let hair = px(0.01);
        for (text, scale) in [
            (13, 1.2),
            (18, 1.2),
            (13, 1.25),
            (18, 1.25),
            (13, 1.5),
            (18, 1.5),
            (13, 2.),
            (18, 2.),
        ] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            // Windows are counted in device pixels: `pixels(width)` is a
            // `width` px window's, and one `n` device pixels wide is
            // `width(n)` px.
            let pixels = |width: f32| (width * scale).round() as i32;
            let width = |n: i32| n as f32 / scale;
            let toolbar = |n: i32, cx: &mut VisualTestContext| {
                cx.simulate_resize(size(px(width(n)), px(490.)));
                cx.update(|window, _| window.set_scale_factor(scale));
                draw(cx);
                cx.debug_bounds("image-toolbar").expect("the toolbar")
            };
            // The windows walked either side of a width found, a device
            // pixel apart: at least 2 px.
            let reach = (2. * scale).ceil() as i32;
            toolbar(pixels(461.), cx);
            // The toolbar's padding and gap as layout sets them.
            let (padding, gap) = cx.update(|window, _| {
                (
                    window.pixel_snap(window.rem_size() * 0.75),
                    window.pixel_snap(window.rem_size() * 0.5),
                )
            });
            // The labelled modes' own boundary: the first window whose modes
            // are labelled, which a 461 px window draws as their menu and a
            // 1,400 px one labelled. From there they lie inside the toolbar's
            // padding. Chosen from their width and the room unrounded, they
            // ran 1.17 px into the padding at 13 pt and scale 1.2.
            let form = format!("{text} pt at scale {scale}, the labelled modes");
            let labelled = |n: i32, cx: &mut VisualTestContext| {
                let bar = toolbar(n, cx);
                (bar, cx.debug_bounds("image-modes"))
            };
            let first = first_drawn(
                (pixels(461.), pixels(1400.)),
                cx,
                |n, cx| labelled(n, cx).1.is_some(),
                &form,
            );
            let (mut menu, mut whole) = (false, false);
            for n in first - reach..=first + reach {
                let (bar, modes) = labelled(n, cx);
                let at = format!("{form} in {} × 490", width(n));
                assert_eq!(
                    modes.is_some(),
                    n >= first,
                    "{at}: the modes are labelled from {} px on, and only there",
                    width(first)
                );
                let Some(modes) = modes else {
                    menu = true;
                    continue;
                };
                whole = true;
                assert!(
                    modes.right() <= bar.right() - padding + hair,
                    "{at}: the modes {modes:?} end inside the toolbar \
                     {bar:?}'s {padding:?} padding"
                );
            }
            assert!(
                menu && whole,
                "{form}: the walk meets the modes as a menu ({menu}) and labelled ({whole})"
            );
            // Beside the mode menu, from a 461 px window to the last before
            // the labelled modes, and beside the labelled modes, from the
            // first of them to a 1,400 px window, the first window whose zoom
            // menu no longer leads a row of its own: it shares the modes' row
            // there, or, where no walk reaches, is labelled zooms, which take
            // a place only where the whole row holds them.
            for (modes_id, windows) in [
                ("image-mode-menu", (pixels(461.), first - 1)),
                ("image-modes", (first, pixels(1400.))),
            ] {
                let form = format!("{text} pt at scale {scale} beside {modes_id}");
                let drawn = |n: i32, cx: &mut VisualTestContext| {
                    let bar = toolbar(n, cx);
                    let Some(modes) = cx.debug_bounds(modes_id) else {
                        panic!("{form} in {} × 490: the modes are drawn", width(n));
                    };
                    (bar, modes, cx.debug_bounds("image-zoom-menu"))
                };
                let holds = first_drawn(
                    windows,
                    cx,
                    |n, cx| {
                        let (_, modes, zooms) = drawn(n, cx);
                        zooms.is_none_or(|zooms| zooms.top() < modes.bottom())
                    },
                    &form,
                );
                // A toolbar with room to spare is one row, the captions
                // beneath it.
                let one_row = toolbar(holds + pixels(8.), cx).size.height;
                let (mut shared, mut within, mut led) = (false, false, false);
                for n in holds - reach..=holds + reach {
                    let (bar, modes, zooms) = drawn(n, cx);
                    let at = format!("{form} in {} × 490", width(n));
                    let Some(zooms) = zooms else {
                        panic!("{at}: the zoom menu is drawn");
                    };
                    let room = bar.size.width - padding * 2.;
                    let run = modes.right() - (bar.left() + padding) + gap + zooms.size.width;
                    let sharing = zooms.top() < modes.bottom();
                    assert_eq!(
                        sharing,
                        n >= holds,
                        "{at}: the zoom menu shares the modes' row from {} px on, and only there",
                        width(holds)
                    );
                    if sharing {
                        shared = true;
                        within |= room - run < px(1.);
                        assert!(
                            (zooms.left() - modes.right() - gap).abs() < hair
                                && zooms.right() <= bar.right() - padding + hair,
                            "{at}: the zoom menu {zooms:?} keeps the modes' {modes:?} row, \
                             {gap:?} after them, inside the toolbar {bar:?}'s {padding:?} padding"
                        );
                        assert!(
                            (bar.size.height - one_row).abs() < hair,
                            "{at}: the toolbar {bar:?} is one row, {one_row:?} tall as with room \
                             to spare"
                        );
                    } else {
                        led = true;
                        assert!(
                            run > room + hair,
                            "{at}: the zoom menu {zooms:?} leads a row of its own where the \
                             {run:?} run fits the {room:?} room"
                        );
                    }
                }
                assert!(
                    shared && within && led,
                    "{form}: the walk meets the zoom menu leading its own row ({led}), \
                     sharing the modes' ({shared}) and within a pixel of the room ({within})"
                );
            }
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }

    /// Where the zoom menu shares the modes' row, the two are one run the
    /// layout never breaks, so the toolbar keeps the row chosen from its
    /// width as drawn in the window whose room that run fills to the device
    /// pixel: at 18 pt and scale 1.75 beside the mode menu, 1,164 device
    /// pixels wide, run and room are 244 px as drawn, and at 13 pt and scale
    /// 1.4 beside the labelled modes, 901 wide, 299.29 px. Laid out as two
    /// of the row's items, the zoom menu wrapped onto a row of its own in
    /// both, beneath modes it fit beside: the layout reaches the room from
    /// the column's width divided by the scale and multiplied back, a
    /// float's error short of the run (243.99998 px). Each window is found
    /// by bisection on the drawn toolbar and read with one either side.
    #[gpui::test]
    async fn the_zoom_menu_keeps_the_modes_row_its_run_fills_exactly(cx: &mut TestAppContext) {
        let png = |text: &[u8]| crate::system_preview::tests::png(Some(text));
        let (before, after) = (png(b"before"), png(b"after"));
        let input = image_commits(&[Some(&before), Some(&after)]);
        let (_fixture, app, cx) = history_window_from(cx, input).await;
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
        settle(&app, cx).await;
        let hair = px(0.01);
        for (text, scale, modes_id) in [(18, 1.75, "image-mode-menu"), (13, 1.4, "image-modes")] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            let form = format!("{text} pt at scale {scale} beside {modes_id}");
            // Windows are counted in device pixels, as in
            // `the_zoom_menu_keeps_the_modes_row_wherever_the_row_fits`.
            let pixels = |width: f32| (width * scale).round() as i32;
            let width = |n: i32| n as f32 / scale;
            let toolbar = |n: i32, cx: &mut VisualTestContext| {
                cx.simulate_resize(size(px(width(n)), px(490.)));
                cx.update(|window, _| window.set_scale_factor(scale));
                draw(cx);
                cx.debug_bounds("image-toolbar").expect("the toolbar")
            };
            toolbar(pixels(461.), cx);
            let (padding, gap) = cx.update(|window, _| {
                (
                    window.pixel_snap(window.rem_size() * 0.75),
                    window.pixel_snap(window.rem_size() * 0.5),
                )
            });
            // The first window with the labelled modes ends the mode menu's.
            let first = first_drawn(
                (pixels(461.), pixels(1400.)),
                cx,
                |n, cx| {
                    toolbar(n, cx);
                    cx.debug_bounds("image-modes").is_some()
                },
                &form,
            );
            let windows = if modes_id == "image-modes" {
                (first, pixels(1400.))
            } else {
                (pixels(461.), first - 1)
            };
            let drawn = |n: i32, cx: &mut VisualTestContext| {
                let bar = toolbar(n, cx);
                let Some(modes) = cx.debug_bounds(modes_id) else {
                    panic!("{form} in {} × 490: the modes are drawn", width(n));
                };
                (bar, modes, cx.debug_bounds("image-zoom-menu"))
            };
            let holds = first_drawn(
                windows,
                cx,
                |n, cx| {
                    let (_, modes, zooms) = drawn(n, cx);
                    zooms.is_none_or(|zooms| zooms.top() < modes.bottom())
                },
                &form,
            );
            let mut exact = false;
            for n in holds - 1..=holds + 1 {
                let (bar, modes, zooms) = drawn(n, cx);
                let at = format!("{form} in {} × 490", width(n));
                let Some(zooms) = zooms else {
                    panic!("{at}: the zoom menu is drawn");
                };
                let room = bar.size.width - padding * 2.;
                let run = modes.right() - (bar.left() + padding) + gap + zooms.size.width;
                let sharing = zooms.top() < modes.bottom();
                exact |= sharing && (run - room).abs() < hair;
                assert_eq!(
                    sharing,
                    run <= room + hair,
                    "{at}: the zoom menu {zooms:?} shares the modes' {modes:?} row exactly where \
                     the {run:?} run fits the {room:?} room"
                );
            }
            assert!(
                exact,
                "{form}: the walk meets the run filling the room to the device pixel"
            );
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }

    /// The first of the device widths past `lo` up to `hi` whose window
    /// draws what `drawn` looks for, bisected on what is drawn: `drawn` is
    /// false at `lo` and true at `hi`, which the search checks, and once
    /// true as the window widens it stays true, which the caller's walk
    /// checks around the width found.
    fn first_drawn(
        (mut lo, mut hi): (i32, i32),
        cx: &mut VisualTestContext,
        drawn: impl Fn(i32, &mut VisualTestContext) -> bool,
        what: &str,
    ) -> i32 {
        assert!(!drawn(lo, cx), "{what}: not drawn {lo} device pixels wide");
        assert!(drawn(hi, cx), "{what}: drawn {hi} device pixels wide");
        while hi - lo > 1 {
            let middle = lo + (hi - lo) / 2;
            if drawn(middle, cx) {
                hi = middle;
            } else {
                lo = middle;
            }
        }
        hi
    }

    /// The mode menu and the zoom menu are as wide as layout draws them
    /// reading their widest choice, whatever they read, so choosing a mode
    /// or a zoom moves nothing after them: at 13 and 18 pt in a 461 × 490
    /// window, at the test window's scale factor, 2, and at 1.5, 1.25 and
    /// 1.2, each keeps one width through every choice. Its width summed
    /// unrounded, the mode menu drew "Side by side" 161 px wide and "Wipe"
    /// 160.5 px at 18 pt and scale 2.
    #[gpui::test]
    async fn the_mode_and_zoom_menus_keep_one_width_through_their_choices(cx: &mut TestAppContext) {
        let png = |text: &[u8]| crate::system_preview::tests::png(Some(text));
        let (before, after) = (png(b"before"), png(b"after"));
        let input = image_commits(&[Some(&before), Some(&after)]);
        let (_fixture, app, cx) = history_window_from(cx, input).await;
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
        settle(&app, cx).await;
        for (text, scale) in [
            (13, 2.),
            (18, 2.),
            (13, 1.5),
            (18, 1.5),
            (13, 1.25),
            (18, 1.25),
            (13, 1.2),
            (18, 1.2),
        ] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(461.), px(490.)));
            cx.update(|window, _| window.set_scale_factor(scale));
            draw(cx);
            let mut width = |menu: &'static str, choose: &dyn Fn(&mut GitTurtle)| {
                app.update(cx, |app, cx| {
                    choose(app);
                    cx.notify();
                });
                draw(cx);
                let at = format!("{text} pt at scale {scale}");
                cx.debug_bounds(menu)
                    .unwrap_or_else(|| panic!("{at}: the {menu}"))
                    .size
                    .width
            };
            let modes: Vec<Pixels> = MODES
                .iter()
                .map(|&(mode, _)| {
                    width("image-mode-menu", &move |app: &mut GitTurtle| {
                        app.set_image_mode(mode)
                    })
                })
                .collect();
            let zooms: Vec<Pixels> = ZOOMS
                .iter()
                .map(|&(zoom, _)| {
                    width("image-zoom-menu", &move |app: &mut GitTurtle| {
                        app.set_image_mode(MODES[0].0);
                        app.set_image_zoom(zoom)
                    })
                })
                .collect();
            for (menu, widths) in [("image-mode-menu", modes), ("image-zoom-menu", zooms)] {
                assert!(
                    widths
                        .iter()
                        .all(|width| (*width - widths[0]).abs() < px(0.01)),
                    "{text} pt at scale {scale}: the {menu} keeps one width, not {widths:?}"
                );
            }
            app.update(cx, |app, cx| {
                app.set_image_mode(MODES[0].0);
                app.set_image_zoom(0.);
                cx.notify();
            });
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }

    /// A source image's zoom menu, its toolbar's first group, gives its
    /// inset back to the toolbar's padding as a comparison's zoom menu does
    /// where it leads a row, so "Fit" starts where the source's name does:
    /// at 13 and 18 pt in 461 × 490 and 1000 × 680 windows, wherever the
    /// zooms are a menu, the menu starts one inset before the name, and the
    /// walk meets one. The comparison's test covered a source's first group
    /// by no case.
    #[gpui::test]
    async fn a_source_image_s_zoom_menu_starts_where_its_name_does(cx: &mut TestAppContext) {
        let png = crate::system_preview::tests::png(Some(b"source"));
        let (_fixture, app, cx) = history_window_from(cx, image_commits(&[Some(&png)])).await;
        cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
        crate::views::tests::show_source(&app, cx, "image").await;
        let slack = px(0.5);
        let mut met = false;
        for (text, width, height) in SIZES {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            let Some(menu) = cx.debug_bounds("image-zoom-menu") else {
                continue;
            };
            met = true;
            let name = cx
                .debug_bounds("image-side-name-1")
                .expect("the source's name");
            let inset = cx.update(|_, _| appearance::ui_size(crate::ICON_INSET));
            assert!(
                (menu.left() + inset - name.left()).abs() <= slack,
                "at {text} pt in {width} × {height}: the zoom menu {menu:?} starts one inset \
                 ({inset:?}) before the source's name {name:?}"
            );
        }
        assert!(met, "the walk meets a source's zoom menu");
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }

    /// A changed image whose After alone offers its open control, as where
    /// Before's bytes establish no type the system can open, places it from
    /// both captions' rooms, Before's wider name included, so it stands
    /// where a changed image's After control does with both offered. At 13
    /// and 18 pt in 461 × 490 and 1000 × 680 windows, After's control has
    /// the bounds a changed image's has, Before offers none, the zooms keep
    /// their row and the toolbar its height, and the image's box is no lower
    /// or shorter. Only an added image's After stood alone in the tests.
    #[gpui::test]
    async fn an_after_only_changed_image_s_open_control_stands_where_both_do(
        cx: &mut TestAppContext,
    ) {
        let png = |text: &[u8]| crate::system_preview::tests::png(Some(text));
        let (before, after) = (png(b"before"), png(b"after"));
        let steps = [Some(before.as_slice()), Some(after.as_slice())];
        let both = drawn(cx, &steps).await;
        let alone = drawn_with(cx, &steps, |app, cx| {
            crate::views::tests::edit_image_sides(app, cx, |side, image| {
                if side == 0 {
                    image.system_preview = None;
                }
            })
        })
        .await;
        let slack = px(0.5);
        for (((text, width, height), alone), both) in SIZES.iter().zip(&alone).zip(&both) {
            let at = format!("{text} pt in {width} × {height}");
            assert!(alone.opens[0].is_none(), "{at}: Before offers none");
            let (control, theirs) = (
                alone.opens[1].expect("After offers its control"),
                both.opens[1].expect("a changed image offers both"),
            );
            assert!(
                (control.left() - theirs.left()).abs() <= slack
                    && (control.top() - theirs.top()).abs() <= slack
                    && (control.size.width - theirs.size.width).abs() <= slack,
                "{at}: After's control {control:?} stands where it does with both offered \
                 ({theirs:?}), in its form"
            );
            assert!(
                (alone.zooms.top() - both.zooms.top()).abs() <= slack
                    && (alone.toolbar.size.height - both.toolbar.size.height).abs() <= slack,
                "{at}: the zooms {:?} and the toolbar {:?} stay as with both offered ({:?}, {:?})",
                alone.zooms,
                alone.toolbar,
                both.zooms,
                both.toolbar
            );
            assert!(
                alone.image.top() <= both.image.top() + slack
                    && alone.image.size.height >= both.image.size.height - slack,
                "{at}: the image's box {:?} is no lower or shorter than with both offered ({:?})",
                alone.image,
                both.image
            );
        }
    }

    /// Choosing a zoom never changes the toolbar's rows where the Pan menu
    /// fits beside the zooms by less than a pixel: with the zoom menu's
    /// margin there, at 13 pt in a toolbar 355.5 to 356.5 px wide, Fit drew
    /// one row and 100%, drawing the Pan menu, took the modes a row of their
    /// own, the captions and the image moving down. Side by side at 13 pt, a
    /// changed image is walked in 0.25 px steps through the windows whose
    /// toolbar is within a pixel of holding the labelled modes, the zoom
    /// menu and the Pan menu, as `ToolbarWidths` measures them: Fit and 100%
    /// draw the toolbar equally tall, and 100% draws the Pan menu.
    #[gpui::test]
    async fn a_zoom_choice_keeps_the_rows_where_the_pan_menu_just_fits(cx: &mut TestAppContext) {
        let png = |text: &[u8]| crate::system_preview::tests::png(Some(text));
        let (before, after) = (png(b"before"), png(b"after"));
        let input = image_commits(&[Some(&before), Some(&after)]);
        let (_fixture, app, cx) = history_window_from(cx, input).await;
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
        settle(&app, cx).await;
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
        let (rem, row) = cx.update(|window, _| {
            let gap = window.rem_size() * 0.5;
            let modes = group_width(&MODES.map(|(_, name)| name), &MODE_GROUP, window);
            let zoom = widest_menu(&ZOOM_MENU_WIDTH_LABELS, &WIDEST_ZOOM, window);
            let pan = menu_width("Pan", &PAN_MENU, window);
            (window.rem_size(), modes + gap + zoom + gap + pan)
        });
        let room = |width: f32, cx: &mut VisualTestContext| {
            cx.simulate_resize(size(px(width), px(490.)));
            draw(cx);
            let toolbar = cx.debug_bounds("image-toolbar").expect("the toolbar");
            toolbar.size.width - rem * 1.5
        };
        let zoom = |zoom: f32, app: &Entity<GitTurtle>, cx: &mut VisualTestContext| {
            app.update(cx, |app, cx| {
                app.set_image_zoom(zoom);
                cx.notify();
            });
            draw(cx);
            cx.debug_bounds("image-toolbar").expect("the toolbar")
        };
        let mut holds = 400.;
        while room(holds, cx) < row {
            holds += 1.;
            assert!(holds < 1500., "a window holds the row");
        }
        let mut met = 0;
        for step in 0..=12 {
            let width = holds - 2. + step as f32 * 0.25;
            let within = room(width, cx);
            if within < row || within >= row + px(1.) {
                continue;
            }
            met += 1;
            let at = format!("13 pt in {width} × 490, a {within:?} toolbar");
            let fit = zoom(0., &app, cx);
            let hundred = zoom(1., &app, cx);
            assert!(
                cx.debug_bounds("image-pan-menu").is_some(),
                "{at}: at 100% the Pan menu stands beside the zooms"
            );
            assert!(
                (hundred.size.height - fit.size.height).abs() <= px(0.5),
                "{at}: the toolbar is {:?} tall at Fit and {:?} at 100%",
                fit.size.height,
                hundred.size.height
            );
            zoom(0., &app, cx);
        }
        assert!(
            met > 0,
            "the walk meets a toolbar within a pixel of the row"
        );
    }

    /// Where its image would be, an absent side says why in its two
    /// sentences only where each keeps one line, and otherwise in its short
    /// line: at 13 pt in a 461 × 490 window they wrapped into four ragged
    /// lines, "No image on / this side / The file was / added". At 13 and
    /// 18 pt in 461 × 490 an added image's Before and a deleted image's
    /// After draw the short line, and in a 1000 × 680 window at 13 pt, where
    /// each sentence keeps its line, both sentences.
    #[gpui::test]
    async fn an_absent_side_says_why_in_whole_lines(cx: &mut TestAppContext) {
        let png = crate::system_preview::tests::png(Some(b"image"));
        for (absent, steps, short, whole) in [
            (
                0,
                vec![Some(png.as_slice())],
                "No image: file added",
                "No image on this side\nThe file was added",
            ),
            (
                1,
                vec![Some(png.as_slice()), None],
                "No image: file deleted",
                "No image on this side\nThe file was deleted",
            ),
        ] {
            let (_fixture, app, cx) = history_window_from(&mut *cx, image_commits(&steps)).await;
            cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
            settle(&app, cx).await;
            for (text, width, height, drawn) in [
                (13, 461., 490., short),
                (18, 461., 490., short),
                (13, 1000., 680., whole),
            ] {
                cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
                cx.simulate_resize(size(px(width), px(height)));
                draw(cx);
                let selector: &'static str = format!("image-side-empty-{absent}: {drawn}").leak();
                assert!(
                    cx.debug_bounds(selector).is_some(),
                    "side {absent} at {text} pt in {width} × {height} draws {drawn:?}"
                );
            }
            cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
        }
    }

    /// Where an absent side's short line takes two lines in its image's
    /// place, it breaks after its colon, "No image:" then "file added" or
    /// "file deleted", and where it takes one, that line is the whole short
    /// line where the room holds it and otherwise "No image…", at 11, 13 and
    /// 18 pt in 461 × 490 and 1480 × 973 windows at scales 2 and 1.25;
    /// where the sentences each keep a line, they are drawn. Where even the reason does not fit its line, as "file deleted"
    /// at 13 and 18 pt in 461 × 490, it ends in an ellipsis after whole
    /// words, both sentences in the tooltip. Wrapped where the line ran out,
    /// Before read "No image: file / added" Side by side at 13 and 18 pt in
    /// a 461 × 490 window, at scale 1.25 too.
    #[gpui::test]
    async fn an_absent_sides_short_line_breaks_after_its_colon(cx: &mut TestAppContext) {
        let png = crate::system_preview::tests::png(Some(b"image"));
        let windows = [
            (11, 461., 490.),
            (13, 461., 490.),
            (18, 461., 490.),
            (11, 1480., 973.),
            (13, 1480., 973.),
            (18, 1480., 973.),
        ];
        let mut met = std::collections::BTreeSet::new();
        for (absent, steps, short, reason, whole) in [
            (
                0,
                vec![Some(png.as_slice())],
                "No image: file added",
                "file added",
                "No image on this side\nThe file was added",
            ),
            (
                1,
                vec![Some(png.as_slice()), None],
                "No image: file deleted",
                "file deleted",
                "No image on this side\nThe file was deleted",
            ),
        ] {
            let (_fixture, app, cx) = history_window_from(&mut *cx, image_commits(&steps)).await;
            cx.update(|_, cx| {
                appearance::ThemeChoice::Midnight.apply(None, cx);
                cx.set_reduce_motion(true);
            });
            cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
            settle(&app, cx).await;
            for (scale, (text, width, height)) in [2., 1.25]
                .into_iter()
                .flat_map(|scale| windows.map(|window| (scale, window)))
            {
                let at =
                    format!("side {absent} at {text} pt in {width} × {height} at scale {scale}");
                cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
                cx.simulate_resize(size(px(width), px(height)));
                cx.update(|window, _| window.set_scale_factor(scale));
                draw(cx);
                let drawn = super::IN_PLACE
                    .with(|drawn| drawn.borrow()[absent].clone())
                    .unwrap_or_else(|| panic!("{at}: the side says why in its image's place"));
                let lines = drawn.lines;
                let shows = |drawn: &str, cx: &mut VisualTestContext| {
                    cx.debug_bounds(format!("image-side-empty-{absent}: {drawn}").leak())
                        .is_some()
                };
                if shows(short, cx) {
                    match lines.as_slice() {
                        [line] => {
                            // The whole short line where the side's room
                            // holds it, otherwise its label before the
                            // ellipsis.
                            let area = cx
                                .debug_bounds("image-canvas-area")
                                .expect("the image's area");
                            let fits = cx.update(|window, _| {
                                let room = area.size.width / 2. - window.rem_size() * 1.5;
                                let weight = window.text_style().font_weight;
                                crate::views::shaped_width(
                                    short,
                                    appearance::ui_text(11.),
                                    weight,
                                    window,
                                ) <= room - px(1.)
                            });
                            assert_eq!(
                                line,
                                if fits { short } else { "No image…" },
                                "{at}: one line is the whole short line or its label"
                            );
                            met.insert("one line");
                        }
                        [label, rest] => {
                            assert_eq!(label, "No image:", "{at}: {lines:?} break after the colon");
                            met.insert("two lines");
                            if rest != reason {
                                // Where even the reason does not fit its
                                // line, it ends in an ellipsis after whole
                                // words, both sentences in the tooltip.
                                assert!(
                                    rest.strip_suffix('…').is_some_and(|kept| {
                                        reason.starts_with(&format!("{kept} "))
                                    }),
                                    "{at}: {lines:?} give the reason the second line"
                                );
                                assert_eq!(
                                    drawn.tooltip.as_deref(),
                                    Some(whole),
                                    "{at}: the tooltip keeps both sentences"
                                );
                                met.insert("reason cut");
                            }
                            if absent == 0 && text == 13 && width < 500. && scale == 1.25 {
                                assert_eq!(rest, reason, "{at}: QA's frame draws the reason whole");
                                met.insert("QA's frame");
                            }
                        }
                        _ => panic!("{at}: {lines:?} take one or two lines"),
                    }
                } else {
                    assert!(
                        shows(whole, cx),
                        "{at}: draws the sentences or the short line"
                    );
                    assert_eq!(
                        lines,
                        whole.split('\n').collect::<Vec<_>>(),
                        "{at}: each sentence keeps a line"
                    );
                    met.insert("sentences");
                }
            }
            cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
        }
        assert!(
            ["two lines", "QA's frame", "reason cut", "sentences"]
                .iter()
                .all(|case| met.contains(case)),
            "the walk meets each case: {met:?}"
        );
    }

    /// A side whose image could not be shown says why in its image's place
    /// on at most two lines, each ending between words and laid out as one
    /// line, the second ending in an ellipsis where words are left out, with
    /// the whole sentence in its tooltip and accessible name, at 11, 13 and
    /// 18 pt in 461 × 490 and 1480 × 973 windows at scales 2 and 1.25, each
    /// line's shaped text inside the side's room (each is drawn as one line,
    /// cut by its box rather than wrapped, so a line measured for a wider
    /// room kept its height). Side by side at 13 pt in
    /// 461 × 490, "This JPX file is not JP2-compatible and is not decoded on
    /// Linux" took six lines broken inside its words ("JP2-compati / ble")
    /// and showed no tooltip, and at 18 pt three lines ending in an
    /// ellipsis: the clamp was the lines the image's room held. A word is cut
    /// inside where it is wider than the room, or where no line drawn holds
    /// a whole word beside an ellipsis, and it then ends the text, alone on
    /// the last line: so a word of 200 characters, as an error's path or
    /// hash can be, takes one.
    #[gpui::test]
    async fn a_failure_in_the_images_place_takes_two_lines_of_whole_words(cx: &mut TestAppContext) {
        use crate::native_accessibility::written;
        let png = crate::system_preview::tests::png(Some(b"image"));
        let (_fixture, app, cx) =
            history_window_from(&mut *cx, image_commits(&[Some(png.as_slice())])).await;
        cx.update(|_, cx| {
            appearance::ThemeChoice::Midnight.apply(None, cx);
            cx.set_reduce_motion(true);
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
        settle(&app, cx).await;
        let jpx = "This JPX file is not JP2-compatible and is not decoded on Linux";
        // One word of 200 characters, as a path, URL or hash in an error can
        // be, wider than any side's room.
        let token = "0123456789abcdef".repeat(13)[..200].to_owned();
        let sentences = [
            jpx,
            "Image exceeds the 32-million-pixel limit",
            "Image dimensions exceed the 32768-pixel edge limit",
            "AVIF image grids are not decoded on Linux yet",
            "The image took longer than 10 seconds to decode and was stopped.",
            token.as_str(),
        ];
        let windows = [
            (11, 461., 490.),
            (13, 461., 490.),
            (18, 461., 490.),
            (11, 1480., 973.),
            (13, 1480., 973.),
            (18, 1480., 973.),
        ];
        let slack = px(0.5);
        let mut met = std::collections::BTreeSet::new();
        for sentence in sentences {
            crate::views::tests::edit_image_sides(&app, cx, |side, image| {
                if side == 1 {
                    image.image = None;
                    image.render = None;
                    image.message = Some(sentence.to_owned());
                }
            });
            for (scale, (text, width, height)) in [2., 1.25]
                .into_iter()
                .flat_map(|scale| windows.map(|window| (scale, window)))
            {
                let at =
                    format!("{sentence:?} at {text} pt in {width} × {height} at scale {scale}");
                cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
                cx.simulate_resize(size(px(width), px(height)));
                cx.update(|window, _| window.set_scale_factor(scale));
                written::forget();
                draw(cx);
                let drawn = super::IN_PLACE
                    .with(|drawn| drawn.borrow()[1].clone())
                    .unwrap_or_else(|| panic!("{at}: After says why in its image's place"));
                let lines = &drawn.lines;
                assert!(
                    (1..=2).contains(&lines.len()),
                    "{at}: {lines:?} take one or two lines"
                );
                // After's room in the image's area, less its padding, and
                // one line at the reason's size.
                let area = cx
                    .debug_bounds("image-canvas-area")
                    .expect("the image's area");
                let (line, band, room, weight) = cx.update(|window, _| {
                    let band = appearance::ui_text(11.);
                    (
                        super::text_line(band, window),
                        band,
                        area.size.width / 2. - window.rem_size() * 1.5,
                        window.text_style().font_weight,
                    )
                });
                let said = cx
                    .debug_bounds("image-side-empty-1")
                    .expect("After's reason");
                assert!(
                    (said.size.height - line * lines.len() as f32).abs() <= slack
                        && said.left() >= area.center().x - slack
                        && said.right() <= area.right() + slack,
                    "{at}: {said:?} holds its {} lines in After's half of {area:?}",
                    lines.len()
                );
                for (n, drawn_line) in lines.iter().enumerate() {
                    let laid = cx
                        .debug_bounds(format!("image-side-empty-1-line-{n}").leak())
                        .unwrap_or_else(|| panic!("{at}: line {n} is drawn"));
                    assert!(
                        (laid.size.height - line).abs() <= slack,
                        "{at}: line {n}, {drawn_line:?}, is laid out as one line: {laid:?}"
                    );
                    // Its text, shaped, fits the side's room: a line drawn
                    // as one line is cut by its box, never wrapped, so its
                    // height alone cannot show it wider than the room.
                    let shaped = cx.update(|window, _| {
                        crate::views::shaped_width(drawn_line, band, weight, window)
                    });
                    assert!(
                        shaped <= room,
                        "{at}: line {n}, {drawn_line:?}, is {shaped:?} wide, wider than {room:?}"
                    );
                }
                assert!(
                    cx.debug_bounds(format!("image-side-empty-1-line-{}", lines.len()).leak())
                        .is_none(),
                    "{at}: no more lines than {lines:?}"
                );
                // The lines read the sentence's words in order, whole: only
                // the last ends in an ellipsis, after a whole word less any
                // clause punctuation it ends in (`.,;:`), or after part of a
                // word alone on it that does not fit beside one.
                let words: Vec<&str> = sentence.split_whitespace().collect();
                let mut next = 0;
                let last = lines.len() - 1;
                for (n, drawn_line) in lines.iter().enumerate() {
                    let ended = drawn_line.strip_suffix('…');
                    assert!(
                        ended.is_none() || n == last,
                        "{at}: only the last line ends in an ellipsis: {lines:?}"
                    );
                    let tokens: Vec<&str> = ended.unwrap_or(drawn_line).split(' ').collect();
                    for (t, token) in tokens.iter().enumerate() {
                        let word = *words
                            .get(next)
                            .unwrap_or_else(|| panic!("{at}: {lines:?} add words"));
                        next += 1;
                        let ends = ended.is_some() && t + 1 == tokens.len();
                        let bare = word.trim_end_matches(|c: char| ".,;:".contains(c));
                        if *token == word || (ends && *token == bare) {
                            continue;
                        }
                        assert!(
                            ends && tokens.len() == 1 && word.starts_with(token),
                            "{at}: line {n}, {drawn_line:?}, ends inside {word:?}: {lines:?}"
                        );
                        let wide = cx.update(|window, _| {
                            crate::views::shaped_width(&format!("{word}…"), band, weight, window)
                        });
                        assert!(
                            wide > room - px(2.),
                            "{at}: {word:?} is cut though {wide:?} fits beside an ellipsis in {room:?}"
                        );
                        met.insert("a word wider than its line");
                    }
                }
                let cut = lines[last].ends_with('…');
                assert!(
                    cut || next == words.len(),
                    "{at}: {lines:?} say the whole sentence or end in an ellipsis"
                );
                met.insert(if cut { "cut" } else { "whole" });
                if sentence == jpx && text == 13 && width < 500. {
                    assert_eq!(lines.len(), 2, "{at}: QA's frame takes two lines");
                    assert!(cut, "{at}: QA's frame ends in an ellipsis");
                    met.insert("QA's frame");
                }
                if sentence == token {
                    assert!(
                        lines.len() == 1 && cut,
                        "{at}: a word wider than the room takes one cut line: {lines:?}"
                    );
                    met.insert("a 200-character word");
                }
                // The whole sentence stays in its tooltip where words are
                // left out, and always in its accessible name.
                assert_eq!(
                    drawn.tooltip.as_deref(),
                    cut.then_some(sentence),
                    "{at}: the tooltip holds the whole sentence where words are left out"
                );
                let read = written::get("image-side-empty-1")
                    .unwrap_or_else(|| panic!("{at}: the reason is a node"));
                assert_eq!(
                    read.node.value(),
                    Some(sentence),
                    "{at}: read by the whole sentence"
                );
                assert_eq!(
                    crate::views::tests::shows_tooltip(cx, "image-side-empty-1"),
                    cut,
                    "{at}: hovering shows the tooltip only where words are left out"
                );
            }
        }
        assert!(
            [
                "QA's frame",
                "cut",
                "whole",
                "a word wider than its line",
                "a 200-character word"
            ]
            .iter()
            .all(|case| met.contains(case)),
            "the walk meets each case: {met:?}"
        );
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }
}
