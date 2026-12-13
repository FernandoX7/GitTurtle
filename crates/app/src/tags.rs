//! Native tag browser, annotation inspector, and explicit captured actions.
use crate::*;
use focus_reveal::{FocusReveal, Trigger};
use gitturtle_core::{RemoteConfig, Tag, TagCommand, TagDetails};
use gpui_kit::component::WindowExt;
#[cfg(test)]
use gpui_kit::component::scroll::Scrollbar;
use std::{rc::Rc, sync::Arc};

pub(crate) use gitturtle_recovery_ui::tags::{
    DIALOG_FOOTER_GAP, DeleteRemoteTagState, PREPARING, TagBrowser, TagForm,
    build_create_tag_dialog, build_delete_remote_tag_dialog, build_tag_details_dialog,
    build_tags_dialog, error_line, error_tooltip, set_error_line,
};
#[cfg(test)]
pub(crate) use gitturtle_recovery_ui::tags::{
    KEPT_LINE_TEXT, PREPAINT_ALLOCATIONS, REVIEW_TAG, forget_kept_lines, register_alloc_probe,
    review_tag, review_tag_busy_name,
};
#[cfg(test)]
pub(crate) use gitturtle_ui::scroll_cue::{AN_END, SHORTEST_SCROLL_TRACK, settling};
pub(crate) use gitturtle_ui::scroll_cue::{
    EDGE_FADE, NestedScroll, ScrollCue, Surface, bordered_in_place, chain_uniform_list_wheel,
    dialog_cancel, dialog_dismiss_footer, dialog_footer, fade_reach,
};

#[derive(Default)]
pub(super) struct State {
    pub(super) generation: u64,
    pub(super) task: Option<Task<()>>,
    pub(super) draft: Option<Entity<TagForm>>,
    /// The Tags list or Push to… list opened last, for tests.
    #[cfg(test)]
    pub(super) list: Option<FocusReveal>,
    /// The filter of the Tags dialog opened last, for tests.
    #[cfg(test)]
    pub(super) filter: Option<Entity<InputState>>,
}

impl GitTurtle {
    pub(super) fn cancel_tag_action(&mut self) {
        self.tag_actions.generation = self.tag_actions.generation.wrapping_add(1);
        self.tag_actions.task = None;
        if self.operation_busy == Some(PREPARING) {
            self.operation_busy = None;
        }
    }

    pub(super) fn open_tags(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.read_tag_action(
            |repo| repo.tags(),
            |result, this, window, cx| match result {
                Ok(list) => {
                    let host: Rc<dyn gitturtle_recovery_ui::RecoveryHost> =
                        Rc::new(crate::recovery::AppRecoveryHost(cx.entity().downgrade()));
                    let path = this.path.clone();
                    // An unborn HEAD with no commit in History: nothing for a
                    // tag to name.
                    let committed = !(this.commits.is_empty()
                        && this
                            .work_status
                            .as_ref()
                            .is_some_and(|status| status.head.is_none()));
                    let browser =
                        cx.new(|cx| TagBrowser::new(host, path, list, committed, window, cx));
                    #[cfg(test)]
                    {
                        this.tag_actions.list = Some(browser.read(cx).rows.clone());
                    }
                    let filter = browser.read(cx).query.read(cx).focus_handle(cx);
                    #[cfg(test)]
                    {
                        this.tag_actions.filter = Some(browser.read(cx).query.clone());
                    }
                    window.open_alert_dialog(cx, move |dialog, window, cx| {
                        build_tags_dialog(dialog, browser.clone(), window, cx)
                    });
                    // Opening the dialog focuses its shell, which draws no
                    // ring: the filter, the first field, takes focus so the
                    // first frame draws its ring, as the Reflog's does.
                    filter.focus(window, cx);
                    window.refresh();
                }
                Err(error) => {
                    this.operation_error = Some(crate::views::OperationFailure::of(&error))
                }
            },
            window,
            cx,
        );
    }

    fn read_tag_action<T: Send + 'static>(
        &mut self,
        prepare: impl FnOnce(GitRepository) -> anyhow::Result<T> + Send + 'static,
        receive: impl FnOnce(anyhow::Result<T>, &mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.operation_busy.is_some() || self.page != AppPage::Repository {
            return false;
        }
        let Some(repo) = self.repository.clone() else {
            return false;
        };
        let path = repo.path().to_owned();
        self.cancel_tag_action();
        let generation = self.tag_actions.generation;
        self.operation_busy = Some(PREPARING);
        self.operation_error = None;
        let response = self.operations.submit_read(move || prepare(repo));
        self.tag_actions.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Tag preparation was interrupted. Open Tags again."
                ))
            });
            let _ = this.update_in(cx, |this, window, cx| {
                if this.tag_actions.generation != generation {
                    return;
                }
                if this.operation_busy == Some(PREPARING) {
                    this.operation_busy = None;
                }
                this.read_deferred_working(window, cx);
                if this.path.as_ref() == Some(&path) && this.page == AppPage::Repository {
                    receive(result, this, window, cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    pub(crate) fn inspect_tag(&mut self, tag: Tag, window: &mut Window, cx: &mut Context<Self>) {
        self.read_tag_action(
            move |repo| Ok((repo.tag_details(&tag)?, repo.remote_configs()?)),
            |result, this, window, cx| match result {
                Ok((details, remotes)) => this.show_tag_details(details, remotes, window, cx),
                Err(error) => {
                    this.operation_error = Some(crate::views::OperationFailure::of(&error))
                }
            },
            window,
            cx,
        );
    }

    fn show_tag_details(
        &mut self,
        details: TagDetails,
        remotes: Vec<RemoteConfig>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host: Rc<dyn gitturtle_recovery_ui::RecoveryHost> =
            Rc::new(crate::recovery::AppRecoveryHost(cx.entity().downgrade()));
        let path = self.path.clone();
        let details = Arc::new(details);
        let remotes = Arc::new(remotes);
        let annotation = (details.tag.annotated && details.annotation_unavailable.is_none())
            .then(|| text::editor(&details.message, "text", None, window, cx));
        // The Push to… list's scroll, which reveals the button Tab moves onto.
        let list = FocusReveal::new(Trigger::Keyboard);
        #[cfg(test)]
        {
            self.tag_actions.list = Some(list.clone());
        }
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            build_tag_details_dialog(
                dialog,
                Rc::clone(&host),
                path.clone(),
                Arc::clone(&details),
                Arc::clone(&remotes),
                annotation.clone(),
                list.clone(),
                window,
                cx,
            )
        });
    }

    pub(super) fn finish_tag_write(
        &mut self,
        path: &std::path::Path,
        command: &TagCommand,
        succeeded: bool,
        cx: &mut Context<Self>,
    ) {
        if !succeeded {
            return;
        }
        let TagCommand::Create(plan) = command else {
            return;
        };
        if self.tag_actions.draft.as_ref().is_some_and(|draft| {
            let draft = draft.read(cx);
            draft.path.as_deref() == Some(path)
                && draft.name.read(cx).value().trim() == plan.name
                && draft
                    .annotated
                    .then(|| draft.message.read(cx).value().to_string())
                    == plan.annotation
        }) {
            self.tag_actions.draft = None;
        }
    }

    pub(super) fn open_create_tag_at(
        &mut self,
        target: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host: Rc<dyn gitturtle_recovery_ui::RecoveryHost> =
            Rc::new(crate::recovery::AppRecoveryHost(cx.entity().downgrade()));
        let path = self.path.clone();
        let explicit_target = target.is_some();
        let resolved_target = target.unwrap_or_else(|| {
            self.selected_commit
                .and_then(|index| self.commits.get(index))
                .map(|commit| commit.oid.clone())
                .unwrap_or_else(|| "HEAD".into())
        });
        let form = if explicit_target {
            cx.new(|cx| TagForm::new(host, path, resolved_target, window, cx))
        } else {
            self.tag_actions
                .draft
                .as_ref()
                .filter(|form| form.read(cx).path == path)
                .cloned()
                .unwrap_or_else(|| {
                    cx.new(|cx| TagForm::new(host, path, resolved_target, window, cx))
                })
        };
        self.tag_actions.draft = Some(form.clone());
        window.open_alert_dialog(cx, move |dialog, window, _| {
            build_create_tag_dialog(dialog, form.clone(), window)
        });
    }

    pub(super) fn open_create_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_create_tag_at(None, window, cx);
    }

    pub(super) fn prepare_remote_tag_delete(
        &mut self,
        tag: Tag,
        remote: Arc<RemoteConfig>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.operation_busy.is_some() || self.page != AppPage::Repository {
            return;
        }
        let Some(repo) = self.repository.clone() else {
            return;
        };
        let path = repo.path().to_owned();
        let response = self
            .operations
            .submit_read(move || repo.delete_remote_tag_plan(&tag, remote));
        cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Remote tag deletion preparation was interrupted."
                ))
            });
            let _ = this.update_in(cx, |this, window, cx| {
                if this.path.as_ref() != Some(&path) || this.page != AppPage::Repository {
                    return;
                }
                match result {
                    Ok(plan) => this.confirm_remote_tag_delete(Arc::new(plan), window, cx),
                    Err(error) => {
                        this.operation_error = Some(crate::views::OperationFailure::of(&error));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm_remote_tag_delete(
        &mut self,
        plan: Arc<gitturtle_core::DeleteRemoteTagPlan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host: Rc<dyn gitturtle_recovery_ui::RecoveryHost> =
            Rc::new(crate::recovery::AppRecoveryHost(cx.entity().downgrade()));
        let path = self.path.clone();
        let state = DeleteRemoteTagState::new();
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            build_delete_remote_tag_dialog(
                dialog,
                Rc::clone(&host),
                path.clone(),
                Arc::clone(&plan),
                state.clone(),
                window,
                cx,
            )
        });
    }
}

/// The filter of the Tags dialog opened last, for the focus sweep.
#[cfg(test)]
pub(crate) fn filter(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> FocusHandle {
    app.read_with(cx, |app, cx| {
        app.tag_actions
            .filter
            .as_ref()
            .map(|query| query.read(cx).focus_handle(cx))
    })
    .expect("Tags opened")
}

/// Opens Create tag, annotated as it opens, and returns its annotation
/// field, for the prose fields' Tab regression in `views::tests`.
#[cfg(test)]
pub(crate) fn open_tag_annotation(
    app: &mut GitTurtle,
    window: &mut Window,
    cx: &mut Context<GitTurtle>,
) -> Entity<TextareaState> {
    app.open_create_tag(window, cx);
    let form = app.tag_actions.draft.clone().expect("Create tag opens");
    let form = form.read(cx);
    assert!(form.annotated, "Create tag opens annotated");
    form.message.clone()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ::core::prelude::v1::test;
    use gitturtle_core::WriteCommand;
    use gpui_kit::component::{FocusRing, Root, Theme};
    use std::{cell::RefCell, rc::Rc};

    /// Runs Git in `path` with no configuration beyond the fixture identity.
    pub(crate) fn git(path: &std::path::Path, args: &[&str]) {
        let output = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .current_dir(path)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env(
                crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
                crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
            )
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// Three tagged commits: three local tags and three entries in HEAD's
    /// reflog.
    pub(crate) fn tagged_repository(directory: &std::path::Path) -> GitRepository {
        let repo = crate::views::tests::fixture_repository(directory.join("repository"));
        for index in 0..3 {
            let message = format!("Commit {index}");
            git(
                repo.path(),
                &["commit", "--quiet", "--allow-empty", "-m", &message],
            );
            git(repo.path(), &["tag", &format!("v0.{index}")]);
        }
        repo
    }

    /// The application in a window on `repo`, with its palette and focus ring
    /// installed and dialogs opening at rest.
    pub(crate) fn window<'a>(
        cx: &'a mut TestAppContext,
        repo: &GitRepository,
    ) -> (Entity<GitTurtle>, &'a mut VisualTestContext) {
        cx.executor().allow_parking();
        crate::views::tests::init_app(cx);
        cx.update(|cx| {
            // A dialog otherwise slides in on a wall-clock animation.
            cx.set_reduce_motion(true);
        });
        let repo = repo.clone();
        let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
        let observed = captured.clone();
        let (_, cx) = cx.add_window_view(move |window, cx| {
            let app = cx.new(|cx| {
                let mut app = GitTurtle::new(
                    None,
                    Preferences::default(),
                    repository_tabs::Session::default(),
                    activity::State::default(),
                    recovery_drafts::State::default(),
                    window,
                    cx,
                );
                // Finish startup's preference reads before GPUI first polls
                // their reply, as `commit_message`'s fixture does.
                futures::executor::block_on(app.preferences_writer.submit(|| Ok(())))
                    .expect("startup preferences worker replied")
                    .expect("startup preferences queue drained");
                app.page = AppPage::Repository;
                app.path = Some(repo.path().to_owned());
                app.repository = Some(repo);
                app
            });
            *captured.borrow_mut() = Some(app.clone());
            Root::new(app, window, cx)
        });
        let app = observed.borrow_mut().take().unwrap();
        cx.update(|window, cx| app.update(cx, |app, cx| app.apply_appearance(window, cx)));
        draw(cx);
        (app, cx)
    }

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

    /// Returns once the read `open_tags` or `inspect_tag` started has landed.
    /// It runs on the app's operation executor, a thread `run_until_parked`
    /// cannot wait for, and the dialog it prepares opens only with its reply,
    /// so a wait in wall-clock time missed a slow read.
    pub(crate) async fn read_lands(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
        let read = app.update(cx, |app, _| app.tag_actions.task.take());
        read.expect("a tag read was started").await;
    }

    /// The kit's tooltip delay, after which a hover shows its tooltip.
    pub(crate) const TOOLTIP_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

    /// The tooltips hovering `selector` newly paints, by the kit's popover
    /// fill; the pointer then leaves the window until they have gone.
    pub(crate) fn hovered_tooltips(cx: &mut VisualTestContext, selector: &'static str) -> usize {
        const SHOW_DELAY: std::time::Duration = std::time::Duration::from_millis(500);
        let popover = cx.read(|cx| {
            gpui_kit::Background::from(gpui_kit::component::Theme::global(cx).tokens.popover)
        });
        let popups = |cx: &mut VisualTestContext| {
            cx.update(|window, _| {
                window
                    .painted_quads()
                    .into_iter()
                    .filter(|quad| quad.background == popover)
                    .map(|quad| quad.bounds)
                    .collect::<Vec<_>>()
            })
        };
        let before = popups(cx);
        let control = rendered(cx, selector);
        cx.simulate_mouse_move(control.center(), None, Modifiers::default());
        cx.executor().advance_clock(SHOW_DELAY);
        draw(cx);
        let shown = popups(cx)
            .into_iter()
            .filter(|popup| !before.contains(popup))
            .count();
        cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
        cx.executor().advance_clock(SHOW_DELAY);
        draw(cx);
        shown
    }

    pub(crate) fn rendered(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("rendered {selector}"))
    }

    fn logical(bounds: Bounds<ScaledPixels>, scale: f32) -> Bounds<Pixels> {
        let logical = |value: ScaledPixels| px(value.as_f32() / scale);
        Bounds::from_corners(
            point(logical(bounds.left()), logical(bounds.top())),
            point(logical(bounds.right()), logical(bounds.bottom())),
        )
    }

    /// Moves the pointer onto the dialog's backdrop, where it hovers nothing.
    fn park_pointer(cx: &mut VisualTestContext) {
        cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
        draw(cx);
    }

    /// The content mask `control` paints in, read from the fill it paints
    /// under the pointer: GPUI keeps a filled quad's mask whole, and that mask
    /// is the intersection of every ancestor's.
    pub(crate) fn content_mask(
        cx: &mut VisualTestContext,
        control: &'static str,
    ) -> Bounds<Pixels> {
        let surface = rendered(cx, control);
        cx.simulate_mouse_move(surface.center(), None, Modifiers::default());
        draw(cx);
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let device = px(1. / scale);
            let masks = window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    let drawn = logical(quad.bounds, scale);
                    !quad.background.is_transparent()
                        && [
                            (drawn.left(), surface.left()),
                            (drawn.top(), surface.top()),
                            (drawn.right(), surface.right()),
                            (drawn.bottom(), surface.bottom()),
                        ]
                        .into_iter()
                        .all(|(drawn, expected)| (drawn - expected).abs() < device)
                })
                .map(|quad| logical(quad.content_mask.bounds, scale))
                .collect::<Vec<_>>();
            match masks.as_slice() {
                [mask, rest @ ..] if rest.iter().all(|other| other == mask) => *mask,
                _ => panic!("one hovered fill of {control} at {surface:?}, masked by {masks:?}"),
            }
        })
    }

    /// `mask` holds `ring`, within float error of the device pixels both lie
    /// on.
    pub(crate) fn holds(mask: Bounds<Pixels>, ring: Bounds<Pixels>) -> bool {
        let slack = px(0.01);
        mask.left() <= ring.left() + slack
            && mask.top() <= ring.top() + slack
            && mask.right() + slack >= ring.right()
            && mask.bottom() + slack >= ring.bottom()
    }

    /// Where the window painted each quad but the outlines drawn as `ring`
    /// draws its strips, transparent and edged in its width and colour, then
    /// where each of `selectors` lies. A focused Button, field or checkbox
    /// paints those strips when `ring` is installed and a ring taking no room
    /// paints none, so the layouts the ring-room checks compare both take
    /// the installed ring and leave out the same outlines: its strips and any
    /// other outline drawn alike, such as the theme editor's focused colour
    /// picker's 2 px accent edge, in both. The scene orders quads by what each
    /// overlaps, which those strips change, so the quads are listed by place
    /// and size.
    fn layout(
        cx: &mut VisualTestContext,
        selectors: &[&'static str],
        ring: FocusRing,
    ) -> (Vec<Bounds<Pixels>>, Vec<Bounds<Pixels>>) {
        let mut quads: Vec<Bounds<Pixels>> = cx.update(|window, cx| {
            let scale = window.scale_factor();
            let color = Theme::global(cx).ring.alpha(ring.opacity);
            let width = ring.width;
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    let widths = quad.border_widths;
                    !(width > px(0.)
                        && quad.background.is_transparent()
                        && quad.border_color == color
                        && [widths.top, widths.right, widths.bottom, widths.left]
                            .into_iter()
                            .all(|side| (side.as_f32() / scale - f32::from(width)).abs() < 0.01))
                })
                .map(|quad| logical(quad.bounds, scale))
                .collect()
        });
        let key = |bounds: &Bounds<Pixels>| {
            (
                bounds.left(),
                bounds.top(),
                bounds.size.width,
                bounds.size.height,
            )
        };
        quads.sort_by(|a, b| key(a).partial_cmp(&key(b)).expect("finite bounds"));
        let elements = selectors
            .iter()
            .map(|selector| rendered(cx, selector))
            .collect();
        (quads, elements)
    }

    /// The first painted quad or element of `selectors` that lies elsewhere
    /// in `after` than in `before`.
    fn first_move(
        (before_quads, before_elements): &(Vec<Bounds<Pixels>>, Vec<Bounds<Pixels>>),
        (after_quads, after_elements): &(Vec<Bounds<Pixels>>, Vec<Bounds<Pixels>>),
        selectors: &[&'static str],
    ) -> Option<String> {
        if before_quads.len() != after_quads.len() {
            return Some(format!(
                "the painted quads: {} instead of {}",
                after_quads.len(),
                before_quads.len()
            ));
        }
        let quad = before_quads
            .iter()
            .zip(after_quads)
            .enumerate()
            .find(|(_, (before, after))| before != after)
            .map(|(index, (before, after))| {
                format!("painted quad {index} from {before:?} to {after:?}")
            });
        quad.or_else(|| {
            selectors
                .iter()
                .zip(before_elements.iter().zip(after_elements))
                .find(|(_, (before, after))| before != after)
                .map(|(selector, (before, after))| {
                    format!("{selector} from {before:?} to {after:?}")
                })
        })
    }

    /// A wheel step down at `position`, which every scrolling container under
    /// it takes as far as it can move.
    fn wheel(cx: &mut VisualTestContext, position: Point<Pixels>) {
        scroll_down(cx, position, ScrollDelta::Lines(point(0., -3.)));
    }

    /// Scrolls every container under `position` down by `delta`, as far as
    /// each can move.
    pub(crate) fn scroll_down(
        cx: &mut VisualTestContext,
        position: Point<Pixels>,
        delta: ScrollDelta,
    ) {
        cx.simulate_mouse_move(position, None, Modifiers::default());
        draw(cx);
        cx.simulate_event(ScrollEvent {
            position,
            delta,
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: Default::default(),
        });
        draw(cx);
    }

    pub(crate) fn install_ring(
        cx: &mut VisualTestContext,
        app: &Entity<GitTurtle>,
        ring: FocusRing,
    ) {
        cx.update(|window, cx| {
            Theme::global_mut(cx).button_focus_ring = ring;
            app.update(cx, |_, cx| cx.notify());
            window.refresh();
        });
        draw(cx);
    }

    /// Each of `controls` lies in clipping containers. Grown by the installed
    /// Button focus ring's width plus gap, each lies inside the content mask it
    /// paints in. The room that keeps it there moves nothing: the content
    /// fits, and a wheel step over any control scrolls nothing, because the
    /// room's overhang adds nothing a container can scroll to; and laid out
    /// without the room, as a ring taking none lays out, every painted quad,
    /// control and element of `fixed` sits where it does with the room, and
    /// every control's ring is clipped.
    pub(crate) fn assert_room_for_rings(
        cx: &mut VisualTestContext,
        app: &Entity<GitTurtle>,
        controls: &[&'static str],
        fixed: &[&'static str],
    ) {
        assert_rings_whole(cx, controls);
        let installed = cx.read(|cx| Theme::global(cx).button_focus_ring);
        let selectors = [controls, fixed].concat();
        park_pointer(cx);
        let with_room = layout(cx, &selectors, installed);
        for &control in controls {
            let center = rendered(cx, control).center();
            wheel(cx, center);
            park_pointer(cx);
            let after = layout(cx, &selectors, installed);
            if let Some(moved) = first_move(&with_room, &after, &selectors) {
                panic!("a wheel step over {control} scrolls content that fits: it moves {moved}");
            }
        }
        assert_room_moves_nothing(cx, app, controls, fixed);
    }

    /// `selector`, a Button holding focus, paints its focus ring's quad at
    /// the installed ring's width and gap around its bounds.
    pub(crate) fn assert_ring_painted(
        cx: &mut VisualTestContext,
        selector: &'static str,
        at: &str,
    ) {
        let control = rendered(cx, selector);
        let ring = cx.read(|cx| Theme::global(cx).button_focus_ring);
        let around = control.dilate(ring.gap + ring.width);
        let painted = cx.update(|window, _| {
            let scale = window.scale_factor();
            window.painted_quads().into_iter().any(|quad| {
                let near = |device: gpui_kit::ScaledPixels, logical: Pixels| {
                    (device.as_f32() - logical.as_f32() * scale).abs() <= 1.
                };
                quad.border_widths.top.as_f32() > 0.
                    && !quad.border_color.is_transparent()
                    && near(quad.bounds.left(), around.left())
                    && near(quad.bounds.top(), around.top())
                    && near(quad.bounds.right(), around.right())
                    && near(quad.bounds.bottom(), around.bottom())
            })
        });
        assert!(
            painted,
            "{at}: {selector} {control:?} draws its ring {around:?}"
        );
    }

    /// Grown by the installed Button focus ring's width plus gap, each of
    /// `controls` lies inside the content mask it paints in, the intersection
    /// of every ancestor's.
    pub(crate) fn assert_rings_whole(cx: &mut VisualTestContext, controls: &[&'static str]) {
        let installed = cx.read(|cx| Theme::global(cx).button_focus_ring);
        assert_eq!(installed, appearance::BUTTON_FOCUS_RING);
        let footprint = installed.gap + installed.width;
        let mut clipped = Vec::new();
        for &control in controls {
            let mask = content_mask(cx, control);
            let ring = rendered(cx, control).dilate(footprint);
            if !holds(mask, ring) {
                clipped.push(format!("{control}: ring {ring:?}, mask {mask:?}"));
            }
        }
        assert!(
            clipped.is_empty(),
            "rings lie outside their content masks:\n{}",
            clipped.join("\n")
        );
    }

    /// Laid out without the ring's room, as a ring taking none lays out, every
    /// painted quad, control and element of `fixed` sits where it does with
    /// the room, and the ring around every control is clipped. The installed
    /// ring is restored afterwards.
    pub(crate) fn assert_room_moves_nothing(
        cx: &mut VisualTestContext,
        app: &Entity<GitTurtle>,
        controls: &[&'static str],
        fixed: &[&'static str],
    ) {
        let installed = cx.read(|cx| Theme::global(cx).button_focus_ring);
        let footprint = installed.gap + installed.width;
        let selectors = [controls, fixed].concat();
        park_pointer(cx);
        let with_room = layout(cx, &selectors, installed);
        install_ring(
            cx,
            app,
            FocusRing {
                width: px(0.),
                gap: px(0.),
                ..installed
            },
        );
        park_pointer(cx);
        let without_room = layout(cx, &selectors, installed);
        if let Some(moved) = first_move(&without_room, &with_room, &selectors) {
            panic!("the room moves {moved}");
        }
        for &control in controls {
            let mask = content_mask(cx, control);
            let ring = rendered(cx, control).dilate(footprint);
            assert!(
                !holds(mask, ring),
                "without room the ring around {control}, {ring:?}, is clipped to {mask:?}"
            );
        }
        install_ring(cx, app, installed);
    }

    /// Applies `interface` as the interface text size, as Settings does.
    pub(crate) fn set_interface_text_size(
        cx: &mut VisualTestContext,
        app: &Entity<GitTurtle>,
        interface: u8,
    ) {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.interface_text_size = interface;
                let code = app.settings.code_text_size;
                appearance::apply_text_sizes(interface, code, window, cx);
                cx.notify();
            })
        });
        draw(cx);
        park_pointer(cx);
    }

    /// Where the list `list`, which keeps `room` around its rows, paints its
    /// scrollbar's track while it overflows: a strip as wide as the scrollbar
    /// at the right of the rows' column, its full height.
    fn scrollbar_track(
        cx: &mut VisualTestContext,
        list: &'static str,
        room: Pixels,
    ) -> Bounds<Pixels> {
        let column = rendered(cx, list).dilate(-room);
        Bounds::from_corners(
            point(column.right() - Scrollbar::width(), column.top()),
            column.bottom_right(),
        )
    }

    /// The scrollbar thumb the last frame painted in `track`: the one filled
    /// quad inside it shorter than the track, which a track's own fill is
    /// not.
    pub(crate) fn painted_thumb(
        cx: &mut VisualTestContext,
        track: Bounds<Pixels>,
    ) -> Option<Bounds<Pixels>> {
        let thumbs: Vec<_> = cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| !quad.background.is_transparent())
                .map(|quad| logical(quad.bounds, scale))
                .filter(|fill| {
                    holds(track, *fill) && fill.size.height < track.size.height - px(0.5)
                })
                .collect()
        });
        assert!(thumbs.len() <= 1, "one thumb in {track:?}, not {thumbs:?}");
        thumbs.first().copied()
    }

    /// The fill of the scrollbar thumb the last frame painted in `track`
    /// ([`painted_thumb`]).
    pub(crate) fn painted_thumb_fill(
        cx: &mut VisualTestContext,
        track: Bounds<Pixels>,
    ) -> Option<gpui_kit::Background> {
        let thumbs: Vec<_> = cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| !quad.background.is_transparent())
                .filter(|quad| {
                    let fill = logical(quad.bounds, scale);
                    holds(track, fill) && fill.size.height < track.size.height - px(0.5)
                })
                .map(|quad| quad.background)
                .collect()
        });
        assert!(thumbs.len() <= 1, "one thumb in {track:?}, not {thumbs:?}");
        thumbs.first().copied()
    }

    /// The fill of the scrollbar track the last frame painted in `track`:
    /// the one filled quad inside it as tall as the track, which a thumb
    /// is not.
    pub(crate) fn painted_track_fill(
        cx: &mut VisualTestContext,
        track: Bounds<Pixels>,
    ) -> Option<gpui_kit::Background> {
        let fills: Vec<_> = cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| !quad.background.is_transparent())
                .filter(|quad| {
                    let fill = logical(quad.bounds, scale);
                    holds(track, fill) && fill.size.height >= track.size.height - px(0.5)
                })
                .map(|quad| quad.background)
                .collect()
        });
        assert!(fills.len() <= 1, "one track in {track:?}, not {fills:?}");
        fills.first().copied()
    }

    /// Scrolls the list `scroll` tracks to `fraction` of its reach.
    fn scroll_list_to(cx: &mut VisualTestContext, scroll: &ScrollHandle, fraction: f32) {
        let end = scroll.max_offset().y;
        scroll.set_offset(point(px(0.), -end * fraction));
        cx.update(|window, _| window.refresh());
        draw(cx);
        park_pointer(cx);
    }

    /// At 13 and 18 pt, the list `list`, which keeps `room` around its rows
    /// and whose `rows` overflow it, paints its scrollbar's thumb at the
    /// right of the rows' column, where the thumb follows the list's offset:
    /// it starts with the track at the top, lies in proportion between, and
    /// ends with the track at the end. The track overlaps no row and no row's
    /// ring, its bounds grown by the installed Button focus ring's gap plus
    /// width.
    pub(crate) fn assert_scroll_cue(
        cx: &mut VisualTestContext,
        app: &Entity<GitTurtle>,
        scroll: &ScrollHandle,
        list: &'static str,
        room: Pixels,
        rows: &[&'static str],
    ) {
        let ring = cx.read(|cx| Theme::global(cx).button_focus_ring);
        assert_eq!(ring, appearance::BUTTON_FOCUS_RING);
        let footprint = ring.gap + ring.width;
        for size in [13, 18] {
            set_interface_text_size(cx, app, size);
            scroll_list_to(cx, scroll, 0.);
            assert!(
                scroll.max_offset().y > px(0.),
                "at {size} pt the rows of {list} overflow it"
            );
            let track = scrollbar_track(cx, list, room);
            let covered: Vec<_> = rows
                .iter()
                .map(|row| (row, rendered(cx, row).dilate(footprint)))
                .filter(|(_, ring)| {
                    ring.intersects(&track) && ring.right() > track.left() + px(0.01)
                })
                .collect();
            assert!(
                covered.is_empty(),
                "at {size} pt the track {track:?} of {list} overlaps rings {covered:?}"
            );

            let top = painted_thumb(cx, track)
                .unwrap_or_else(|| panic!("at {size} pt {list} paints a thumb at its top"));
            // The kit insets its thumb from the track's ends.
            let inset = top.top() - track.top();
            assert!(
                inset >= px(0.) && inset < px(8.),
                "at its top the thumb {top:?} starts with the track {track:?} of {list}"
            );
            for fraction in [0.5, 1.] {
                scroll_list_to(cx, scroll, fraction);
                let thumb = painted_thumb(cx, track).unwrap_or_else(|| {
                    panic!("at {size} pt {list} paints a thumb scrolled to {fraction}")
                });
                let travel = track.size.height - thumb.size.height - inset * 2.;
                let along = (thumb.top() - track.top() - inset) / travel;
                assert!(
                    (along - fraction).abs() < 0.02,
                    "at {size} pt, scrolled to {fraction} of its reach, the thumb {thumb:?} of \
                     {list} lies {along} along its track {track:?}"
                );
            }
            let end = painted_thumb(cx, track).expect("a thumb at the end");
            assert!(
                (track.bottom() - end.bottom() - inset).abs() < px(0.5),
                "at its end the thumb {end:?} ends with the track {track:?} of {list}"
            );
            scroll_list_to(cx, scroll, 0.);
        }
        set_interface_text_size(cx, app, appearance::DEFAULT_INTERFACE_TEXT_SIZE);
    }

    /// At 13 and 18 pt, the list `list`, which keeps `room` around its rows
    /// and whose `rows` fit it, paints no thumb and keeps no gutter: each row
    /// lies `room` inside the list's left and right edges, as it did before
    /// lists drew a scrollbar.
    pub(crate) fn assert_no_scroll_cue(
        cx: &mut VisualTestContext,
        app: &Entity<GitTurtle>,
        list: &'static str,
        room: Pixels,
        rows: &[&'static str],
    ) {
        let inset = room;
        for size in [13, 18] {
            set_interface_text_size(cx, app, size);
            let track = scrollbar_track(cx, list, room);
            assert_eq!(
                painted_thumb(cx, track),
                None,
                "at {size} pt {list} paints a thumb"
            );
            let bounds = rendered(cx, list);
            for row in rows {
                let row_bounds = rendered(cx, row);
                assert!(
                    (row_bounds.left() - bounds.left() - inset).abs() < px(0.01)
                        && (bounds.right() - row_bounds.right() - inset).abs() < px(0.01),
                    "at {size} pt {row} {row_bounds:?} lies {inset:?} inside {list} {bounds:?}"
                );
            }
        }
        set_interface_text_size(cx, app, appearance::DEFAULT_INTERFACE_TEXT_SIZE);
    }

    /// The dialogs' own footers stand on the compact frame every other
    /// action in the app does (`button_frame`): each footer button, OK and
    /// Cancel as `dialog_footer` builds them (Add remote's), Create tag's own
    /// Cancel and Review tag, and forced worktree removal's Cancel and Force
    /// remove worktree, is as tall as the frame, 28 px at the interface size,
    /// at 13 and 18 pt. Every Cancel rests on the palette's `subtle` fill with
    /// a 1 px edge in the dialog's edge, in Midnight and Daylight alike. The kit's
    /// own Buttons stood 26 px at 13 pt and 36 px at 18 pt beside the
    /// dialogs' 28 px controls, and Cancel, once moved, rested transparent,
    /// reading as plain text beside the filled primary.
    #[gpui::test]
    async fn dialog_footers_stand_on_the_compact_frame(cx: &mut TestAppContext) {
        use crate::focus_ring::sweep::open_dialog;
        type Open = Box<dyn Fn(&mut GitTurtle, &mut Window, &mut Context<GitTurtle>)>;
        let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
        let details = app.read_with(cx, |app, _| {
            let repo = app.repository.clone().expect("a repository");
            let tree = repo.worktrees().unwrap().remove(0);
            repo.worktree_details(&tree).unwrap()
        });
        let dialogs: Vec<(&str, Open, &[&'static str])> = vec![
            (
                "Tags",
                Box::new(|app, window, cx| app.open_tags(window, cx)),
                &["dialog-ok: Done"],
            ),
            (
                "Create tag",
                Box::new(|app, window, cx| app.open_create_tag(window, cx)),
                &["cancel-create-tag", "review-tag"],
            ),
            (
                "Add remote",
                Box::new(|app, window, cx| app.open_remote_form(None, window, cx)),
                &["dialog-cancel: Cancel", "dialog-ok: Review settings"],
            ),
            (
                "Force remove worktree",
                Box::new(move |app, window, cx| {
                    app.confirm_force_worktree_removal(details.clone(), window, cx)
                }),
                &[
                    "cancel-force-worktree-removal",
                    "confirm-force-worktree-removal",
                ],
            ),
            (
                "Worktrees",
                Box::new(|app, window, cx| app.open_worktree_manager(window, cx)),
                &["dialog-ok: Done"],
            ),
            (
                "the Reflog",
                Box::new(|app, window, cx| drop(app.open_reflog_browser(window, cx))),
                &["dialog-ok: Done"],
            ),
            (
                "Git profiles",
                Box::new(|app, window, cx| app.open_profiles(window, cx)),
                &["dialog-ok: Done"],
            ),
            (
                "Activity",
                Box::new(|app, window, cx| app.open_activity(window, cx)),
                &["dialog-ok: Done"],
            ),
        ];
        let cancels = [
            "cancel-create-tag",
            "dialog-cancel: Cancel",
            "cancel-force-worktree-removal",
        ];
        cx.simulate_resize(size(px(1280.), px(800.)));
        let mut failures = Vec::new();
        for theme in [
            appearance::ThemeChoice::Midnight,
            appearance::ThemeChoice::Daylight,
        ] {
            cx.update(|window, cx| theme.apply(Some(window), cx));
            let p = cx.update(|_, cx| palette(cx));
            for text in [13, 18] {
                cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
                let frame = appearance::ui_size(28.);
                for (name, open, buttons) in &dialogs {
                    open_dialog(&app, cx, name, |app, window, cx| open(app, window, cx)).await;
                    draw(cx);
                    let at = format!("{name} in {theme:?} at {text} pt");
                    for button in *buttons {
                        let Some(drawn) = cx.debug_bounds(button) else {
                            failures.push(format!("{at} draws no {button}"));
                            continue;
                        };
                        // Snapped to the test window's 2× device pixels.
                        if (drawn.size.height - frame).abs() > px(0.5) {
                            failures.push(format!(
                                "{at}: {button} is {:?} tall, not the frame's {frame:?}",
                                drawn.size.height
                            ));
                        }
                        if !cancels.contains(button) {
                            continue;
                        }
                        // Its own quad at rest: the fill and the edge.
                        let near = |a: f32, b: Pixels| (a - f32::from(b)).abs() < 0.5;
                        let rest = cx.update(|window, _| {
                            let scale = window.scale_factor();
                            window
                                .painted_quads()
                                .into_iter()
                                .filter(|quad| {
                                    near(quad.bounds.origin.x.as_f32() / scale, drawn.origin.x)
                                        && near(
                                            quad.bounds.origin.y.as_f32() / scale,
                                            drawn.origin.y,
                                        )
                                        && near(
                                            quad.bounds.size.height.as_f32() / scale,
                                            drawn.size.height,
                                        )
                                })
                                .collect::<Vec<_>>()
                        });
                        let fill = gpui_kit::Background::from(Hsla::from(rgb(p.subtle)));
                        let edge = Hsla::from(rgb(p.dialog_edge()));
                        // GPUI paints the fill and the edge as quads of their own.
                        let filled = rest.iter().any(|quad| quad.background == fill);
                        let edged = rest.iter().any(|quad| {
                            quad.border_widths.bottom.as_f32() > 0. && quad.border_color == edge
                        });
                        if !(filled && edged) {
                            failures.push(format!(
                                "{at}: {button} rests as {:?}, not on subtle with the dialog edge",
                                rest.iter()
                                    .map(|quad| (
                                        quad.background,
                                        quad.border_color,
                                        quad.border_widths
                                    ))
                                    .collect::<Vec<_>>()
                            ));
                        }
                    }
                    cx.update(|window, cx| window.close_all_dialogs(cx));
                    draw(cx);
                }
            }
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
        assert!(failures.is_empty(), "{failures:#?}");
    }

    /// Opens Settings, as its shortcut does over an open dialog, and
    /// presses `control` where the last frame drew it before a frame shows
    /// Settings: the press reaches the handler the Repository page's frame
    /// gave the control, which the next frame dims.
    fn press_as_settings_open(
        app: &Entity<GitTurtle>,
        cx: &mut VisualTestContext,
        control: &'static str,
    ) {
        let position = rendered(cx, control).center();
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.show_settings(window, cx));
            let button = gpui::MouseButton::Left;
            let modifiers = Modifiers::default();
            window.dispatch_event(
                gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                    button,
                    position,
                    modifiers,
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            window.dispatch_event(
                gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                    button,
                    position,
                    modifiers,
                    click_count: 1,
                }),
                cx,
            );
        });
        draw(cx);
    }

    /// Off the Repository page Tags' actions are refused, as each is
    /// announced (`workspace::dialog_refusal`), and their handlers refuse
    /// with them: a tag's row pressed as Settings opens leaves Tags open and
    /// reads nothing, and Delete local tag… leaves the tag's inspector open
    /// and asks for no review. The handlers checked only the repository and
    /// the write, so the row closed Tags for a read the page then refused,
    /// and Delete closed the inspector and asked to review deleting the tag
    /// over Settings.
    #[gpui::test]
    async fn tag_actions_refuse_off_the_repository_page(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        let dialog_open =
            |cx: &mut VisualTestContext| cx.update(|window, cx| window.has_active_dialog(cx));
        let refused = |control: &str| crate::workspace::refusals::get(control);
        let off_page = Some(crate::workspace::refusals::Refusal {
            announced: true,
            dimmed: true,
        });

        cx.update(|window, cx| app.update(cx, |app, cx| app.open_tags(window, cx)));
        read_lands(&app, cx).await;
        draw(cx);
        press_as_settings_open(&app, cx, "tag-row-0");
        assert!(dialog_open(cx), "the row leaves Tags open");
        assert_eq!(refused("tag-row-0"), off_page, "the row is refused");
        assert!(
            app.read_with(cx, |app, _| app.tag_actions.task.is_none()
                && app.operation_busy.is_none()),
            "the row reads nothing"
        );
        cx.update(|window, cx| {
            window.close_dialog(cx);
            app.update(cx, |app, cx| app.show_history(window, cx));
        });
        draw(cx);

        let tag = repo.tags().unwrap().tags[0].clone();
        cx.update(|window, cx| app.update(cx, |app, cx| app.inspect_tag(tag, window, cx)));
        read_lands(&app, cx).await;
        draw(cx);
        press_as_settings_open(&app, cx, "delete-local-tag");
        assert!(
            cx.debug_bounds("operation-consequences").is_none(),
            "Delete asks for no review"
        );
        assert!(
            cx.debug_bounds("tag-inspector-title").is_some(),
            "Delete leaves the inspector open"
        );
        assert_eq!(
            refused("delete-local-tag"),
            off_page,
            "Delete local tag… is refused"
        );
    }

    /// An error line without a size of its own, as the profile form's, is
    /// drawn at the size a dialog's text inherits and prepaints a steady
    /// frame without allocating: under a dialog in a 1480 × 980 window, at
    /// 13 and 18 pt, a one-line report is as tall as a line of the dialog's
    /// own text beside it, and a frame drawn again with nothing changed
    /// prepaints the line once with no allocation. Read from the window's
    /// text style on each prepaint, its size built GPUI's default style,
    /// whose font features are an allocation, on every frame however steady.
    #[gpui::test]
    async fn a_line_without_a_size_prepaints_a_steady_frame_without_allocating(
        cx: &mut TestAppContext,
    ) {
        register_alloc_probe(crate::test_support::allocations);
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        cx.simulate_resize(size(px(1480.), px(980.)));
        draw(cx);
        cx.update(|window, cx| {
            window.open_alert_dialog(cx, |dialog, window, cx| {
                dialog
                    .child(
                        div()
                            .debug_selector(|| "probe-dialog-text".into())
                            .child("Profile name"),
                    )
                    .child(error_line(
                        "probe-error-line",
                        "Saving the profile failed",
                        None,
                        window,
                        cx,
                    ))
            })
        });
        for interface in [13, 18] {
            set_interface_text_size(cx, &app, interface);
            draw(cx);
            let inherited = rendered(cx, "probe-dialog-text").size.height;
            let drawn = rendered(cx, "probe-error-line").size.height;
            assert_eq!(
                drawn, inherited,
                "at {interface} pt the line is one line of the dialog's text"
            );
            PREPAINT_ALLOCATIONS.set((0, 0));
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            assert_eq!(
                PREPAINT_ALLOCATIONS.get(),
                (1, 0),
                "at {interface} pt a steady frame prepaints the line once, allocating nothing"
            );
        }
        set_interface_text_size(cx, &app, appearance::DEFAULT_INTERFACE_TEXT_SIZE);
    }

    /// An error line keeps its state key and its text for its id
    /// (`kept_line`): under Create tag, frames at rest find both without
    /// an allocation, for a one-line report and for a report past 16 KiB,
    /// which the line carries cut; a new report is copied once, as the next
    /// frame draws it, and the key, formatted as the line is first drawn, is
    /// kept through every report. The line's accessible value is each report
    /// as it is carried. Every frame formatted the line's key and copied its
    /// report.
    #[gpui::test]
    async fn an_error_line_builds_its_key_and_text_only_on_a_change(cx: &mut TestAppContext) {
        use crate::native_accessibility::{bounded_accessible_text, written};
        register_alloc_probe(crate::test_support::allocations);
        // Empty, as a GPUI test's seeds share the thread and its cache.
        forget_kept_lines();
        let fixture = tempfile::tempdir().unwrap();
        let (_app, form, cx) = create_lightweight_tag(cx, fixture.path());
        // The allocations finding the line's key and text took while `report`
        // was set and drawn, and the value the line was written with.
        let drawn = |cx: &mut VisualTestContext, report: &str| {
            KEPT_LINE_TEXT.set((0, 0));
            written::forget();
            cx.update(|window, cx| {
                form.update(cx, |form, cx| {
                    set_error_line(&mut form.error, report, window, cx);
                    cx.notify();
                })
            });
            draw(cx);
            let (lines, allocations) = KEPT_LINE_TEXT.get();
            assert!(lines > 0, "the form draws its error line");
            let value = written::get("tag-preparation-error")
                .and_then(|line| line.node.value().map(str::to_owned));
            (allocations, value)
        };
        let at_rest = |at: &str, cx: &mut VisualTestContext| {
            KEPT_LINE_TEXT.set((0, 0));
            for _ in 0..3 {
                form.update(cx, |_, cx| cx.notify());
                draw(cx);
            }
            let (lines, allocations) = KEPT_LINE_TEXT.get();
            assert!(lines >= 3, "{at}: each frame draws the line");
            assert_eq!(
                allocations, 0,
                "{at}: frames at rest build neither the line's key nor its text"
            );
        };
        // Longer than the 23 bytes a shared string holds in place, so its
        // copy is an allocation.
        const EXISTS: &str = "Tag v9.0 already exists in this repository";
        let (first, value) = drawn(cx, EXISTS);
        assert!(
            first > 1,
            "the first frame formats the key and copies the text"
        );
        assert_eq!(value.as_deref(), Some(EXISTS));
        at_rest("a one-line report", cx);

        let long = "remote: hook declined the tag\n".repeat(1_000);
        let carried = bounded_accessible_text(long.as_str());
        assert!(carried.len() < long.len(), "the report is carried cut");
        let (copied, value) = drawn(cx, &long);
        assert!(copied > 0, "a new report is copied");
        assert_eq!(value.as_deref(), Some(&*carried), "carried cut");
        at_rest("a report past 16 KiB", cx);

        let (copied, value) = drawn(cx, EXISTS);
        assert_eq!(
            copied, 1,
            "the one-line report is copied once, into its shared text, and the key is kept"
        );
        assert_eq!(value.as_deref(), Some(EXISTS));
        at_rest("the one-line report again", cx);
    }

    /// Create tag opened over a tagged repository in a 1480 × 980 window,
    /// naming a lightweight tag, which needs no annotation: the window and
    /// its form.
    fn create_lightweight_tag<'a>(
        cx: &'a mut TestAppContext,
        fixture: &std::path::Path,
    ) -> (
        Entity<GitTurtle>,
        Entity<TagForm>,
        &'a mut VisualTestContext,
    ) {
        let repo = tagged_repository(fixture);
        let (app, cx) = window(cx, &repo);
        cx.simulate_resize(size(px(1480.), px(980.)));
        draw(cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_create_tag(window, cx)));
        draw(cx);
        let form = app
            .read_with(cx, |app, _| app.tag_actions.draft.clone())
            .expect("Create tag opens");
        cx.update(|window, cx| {
            form.update(cx, |form, cx| {
                form.annotated = false;
                form.name
                    .update(cx, |name, cx| name.set_value("v9.0", window, cx))
            })
        });
        draw(cx);
        (app, form, cx)
    }

    /// Review tag's accessibility node as the window would write it now,
    /// built inside a draw as `views::tests::input_node` builds a field's,
    /// and the tooltip the next frame builds it with, which no node carries.
    fn review_tag_frame(
        form: &Entity<TagForm>,
        cx: &mut VisualTestContext,
    ) -> (gpui::accesskit::Node, Option<&'static str>) {
        let form = form.clone();
        let node = crate::views::tests::view_node(cx, move |window, cx| {
            use gpui::Element as _;
            let button = review_tag(form.clone(), cx).base(window, cx);
            let element = RenderOnce::render(button, window, cx).into_element();
            let mut node =
                gpui::accesskit::Node::new(element.a11y_role().expect("Review tag's role"));
            element.write_a11y_info(&mut node);
            node
        });
        // What the window's frame records, as the node's build did too.
        crate::workspace::refusals::forget();
        REVIEW_TAG.with(|review| review.set(None));
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
        (node, REVIEW_TAG.with(|review| review.get()))
    }

    /// Create tag's Review tag follows a write as Tags' own actions do. A
    /// write that ends within the busy look's delay leaves it looking
    /// available in every frame, announced unavailable, by a name that says
    /// why, only while the write runs. A slower write refuses a press at
    /// once, before anything changes, and dims it, its tooltip saying why,
    /// once the write has run 200 ms; when the write ends it is available
    /// again and Enter opens the tag's review. Its name is read from the
    /// node it writes. It belonged to the kit's
    /// footer, which drew it available through any write, and a press set
    /// the form's error. Enter, after each press, changes nothing either.
    #[gpui::test]
    async fn review_tag_waits_for_the_busy_look(cx: &mut TestAppContext) {
        use crate::workspace::BUSY_REASON;
        use crate::workspace::refusals::{self, Refusal};
        let fixture = tempfile::tempdir().unwrap();
        let (app, form, cx) = create_lightweight_tag(cx, fixture.path());
        // What the next frame built Review tag with: its announced and
        // drawn availability, whether its node is disabled and named by
        // why, and its tooltip.
        let frame = |cx: &mut VisualTestContext| {
            let (node, tooltip) = review_tag_frame(&form, cx);
            (
                refusals::get("review-tag"),
                node.role(),
                node.is_disabled(),
                node.label() == Some(review_tag_busy_name(BUSY_REASON).as_str()),
                tooltip,
            )
        };
        let state = |announced, dimmed, busy, tooltip| {
            (
                Some(Refusal { announced, dimmed }),
                gpui::accesskit::Role::Button,
                announced,
                busy,
                tooltip,
            )
        };
        let at_rest = state(false, false, false, None);
        let busy = true;
        let start = |cx: &mut VisualTestContext| {
            let held = app.update(cx, |app, _| app.operations.hold());
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.write(WriteCommand::StageAll, "Working…", window, cx)
                })
            });
            held
        };
        async fn release(
            app: &Entity<GitTurtle>,
            held: crate::operations::Held,
            cx: &mut VisualTestContext,
        ) {
            drop(held);
            let write = app
                .update(cx, |app, _| app.operation_task.take())
                .expect("the write");
            write.await;
            crate::views::tests::settle(app, cx).await;
        }
        let untouched = |cx: &mut VisualTestContext, at: &str| {
            assert!(
                cx.update(|window, cx| window.has_active_dialog(cx))
                    && cx.debug_bounds("create-tag-dialog-title").is_some(),
                "{at}: Create tag stays open"
            );
            let (error, pending) =
                form.read_with(cx, |form, cx| (form.error.clone(), form.pending(cx)));
            assert_eq!(
                (error, pending),
                (None, false),
                "{at}: the form is unchanged"
            );
            assert!(
                app.read_with(cx, |app, _| app.tag_actions.task.is_none()),
                "{at}: nothing is read"
            );
        };
        assert_eq!(frame(cx), at_rest, "at rest");

        // A quick write: announced unavailable while it runs, never dimmed.
        let held = start(cx);
        assert_eq!(frame(cx), state(true, false, busy, None), "a quick write");
        release(&app, held, cx).await;
        assert_eq!(frame(cx), at_rest, "after a quick write");

        // A slow write: a press is refused at once and changes nothing.
        let held = start(cx);
        assert_eq!(frame(cx), state(true, false, busy, None), "a write starts");
        let review = rendered(cx, "review-tag");
        cx.simulate_click(review.center(), Modifiers::default());
        frame(cx);
        untouched(cx, "pressed as the write starts");
        // Each Enter a press of its own, released before the next: one
        // that never comes up holds the key down, and its next key-down
        // is a repeat, which presses nothing.
        let enter_up = |cx: &mut VisualTestContext| {
            cx.simulate_event(gpui::KeyUpEvent {
                keystroke: gpui::Keystroke::parse("enter").unwrap(),
            })
        };
        cx.simulate_keystrokes("enter");
        enter_up(cx);
        frame(cx);
        untouched(cx, "Enter as the write starts");
        cx.executor()
            .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
        cx.executor().run_until_parked();
        assert_eq!(
            frame(cx),
            state(true, true, busy, Some(BUSY_REASON)),
            "once the write looks busy"
        );
        cx.simulate_click(review.center(), Modifiers::default());
        frame(cx);
        untouched(cx, "pressed once the write looks busy");
        cx.simulate_keystrokes("enter");
        enter_up(cx);
        frame(cx);
        untouched(cx, "Enter once the write looks busy");
        release(&app, held, cx).await;
        assert_eq!(frame(cx), at_rest, "after the write");

        // Available again: Enter reads the tag's plan and opens its review.
        cx.simulate_keystrokes("enter");
        read_lands(&app, cx).await;
        draw(cx);
        assert!(
            cx.debug_bounds("operation-consequences").is_some(),
            "Review tag opens the tag's review once the write has ended"
        );
    }

    /// Create tag's Review tag says why it waits in the window's busy
    /// spell's own words (`GitTurtle::busy_reason`), in its name at once and
    /// its tooltip once it dims: while a request of the GitHub panel runs,
    /// that request's reason. It named "the current Git operation" whatever
    /// ran. No route opens Create tag while a request runs, nor the panel
    /// over Create tag, so the request is submitted here as the panel
    /// submits one; the reason has one source either way.
    #[gpui::test]
    async fn review_tag_gives_a_github_requests_reason(cx: &mut TestAppContext) {
        use crate::github_view::{RequestKind, submit_test_request};
        let fixture = tempfile::tempdir().unwrap();
        let (app, form, cx) = create_lightweight_tag(cx, fixture.path());
        for kind in RequestKind::ALL {
            // Held as a slow network holds it.
            let held = app.update(cx, |app, _| app.operations.hold());
            cx.update(|window, cx| {
                app.update(cx, |app, cx| submit_test_request(app, kind, window, cx))
            });
            let (node, tooltip) = review_tag_frame(&form, cx);
            let named = review_tag_busy_name(kind.reason());
            assert_eq!(
                (node.label(), tooltip),
                (Some(named.as_str()), None),
                "{kind:?}: its name says why at once"
            );
            cx.executor()
                .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
            cx.executor().run_until_parked();
            let (node, tooltip) = review_tag_frame(&form, cx);
            assert_eq!(
                (node.label(), tooltip),
                (Some(named.as_str()), Some(kind.reason())),
                "{kind:?}: and its tooltip once it dims"
            );
            drop(held);
            app.read_with(cx, |app, _| app.operations.drain());
            crate::views::tests::settle(&app, cx).await;
            assert_eq!(app.read_with(cx, |app, _| app.operation_busy), None);
        }
    }

    /// A plan read Settings cancels as it opens (`end_preparations`) ends
    /// the form's preparation with it: back on the repository, Review tag is
    /// announced and drawn available, and a press reads the plan again and
    /// opens the tag's review. The form kept a flag only the dropped reply
    /// cleared, so Review tag looked available and refused every press.
    #[gpui::test]
    async fn a_plan_read_dropped_off_the_page_leaves_review_tag_working(cx: &mut TestAppContext) {
        use crate::workspace::refusals::{self, Refusal};
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        cx.simulate_resize(size(px(1480.), px(980.)));
        draw(cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_create_tag(window, cx)));
        draw(cx);
        let form = app
            .read_with(cx, |app, _| app.tag_actions.draft.clone())
            .expect("Create tag opens");
        cx.update(|window, cx| {
            form.update(cx, |form, cx| {
                form.annotated = false;
                form.name
                    .update(cx, |name, cx| name.set_value("v9.0", window, cx))
            })
        });
        draw(cx);
        let review = rendered(cx, "review-tag");
        // The read waits behind a held executor until Settings shows.
        let held = app.update(cx, |app, _| app.operations.hold());
        cx.simulate_click(review.center(), Modifiers::default());
        refusals::forget();
        draw(cx);
        assert!(
            form.read_with(cx, |form, cx| form.pending(cx)),
            "the plan is read"
        );
        assert_eq!(
            refusals::get("review-tag").map(|refusal| refusal.announced),
            Some(true),
            "Review tag is refused while its read runs"
        );
        // Settings opens over the dialog before the read lands, and
        // cancels it.
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
        assert!(
            app.read_with(cx, |app, _| app.tag_actions.task.is_none()),
            "Settings cancels the plan read"
        );
        drop(held);
        app.read_with(cx, |app, _| app.operations.drain());
        draw(cx);
        assert!(
            !form.read_with(cx, |form, cx| form.pending(cx)),
            "the dropped read leaves the form preparing"
        );
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_history(window, cx)));
        refusals::forget();
        draw(cx);
        assert!(
            cx.update(|window, cx| window.has_active_dialog(cx)),
            "Create tag stays open"
        );
        assert_eq!(
            refusals::get("review-tag"),
            Some(Refusal {
                announced: false,
                dimmed: false
            }),
            "Review tag is available on the repository again"
        );
        cx.simulate_click(review.center(), Modifiers::default());
        read_lands(&app, cx).await;
        draw(cx);
        assert!(
            cx.debug_bounds("operation-consequences").is_some(),
            "Review tag opens the tag's review"
        );
    }

    /// Cancel closes Create tag wherever focus is: with Settings shown over
    /// the open dialog, which takes focus, Cancel asked the focused element
    /// to cancel, which missed the dialog, so it stayed open.
    #[gpui::test]
    async fn cancel_closes_create_tag_with_settings_shown(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        cx.simulate_resize(size(px(1480.), px(980.)));
        draw(cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_create_tag(window, cx)));
        draw(cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
        draw(cx);
        let open =
            |cx: &mut VisualTestContext| cx.update(|window, cx| window.has_active_dialog(cx));
        assert!(open(cx), "Create tag stays open over Settings");
        let cancel = rendered(cx, "cancel-create-tag");
        cx.simulate_click(cancel.center(), Modifiers::default());
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        draw(cx);
        assert!(!open(cx), "Cancel closes Create tag");
    }

    /// Adds `count` local bare remotes, `remote-00` onwards, to `repo`: the
    /// lists only show them, and nothing is fetched or pushed.
    pub(crate) fn add_remotes(fixture: &std::path::Path, repo: &GitRepository, count: usize) {
        for index in 0..count {
            let bare = fixture.join(format!("remote-{index:02}.git"));
            git(
                fixture,
                &["init", "--quiet", "--bare", bare.to_str().unwrap()],
            );
            git(
                repo.path(),
                &[
                    "remote",
                    "add",
                    &format!("remote-{index:02}"),
                    bare.to_str().unwrap(),
                ],
            );
        }
    }

    /// The selectors `name-0` to `name-{count - 1}`.
    pub(crate) fn selectors(name: &str, count: usize) -> Vec<&'static str> {
        (0..count)
            .map(|index| &*format!("{name}-{index}").leak())
            .collect()
    }

    /// The edge fades painted over the list drawn at `list`: the height of
    /// the one along its top and of the one along its bottom, each as wide
    /// as the list and in the palette's canvas, the theme's background,
    /// opaque at the list's edge and clear inward.
    #[cfg(target_os = "linux")]
    pub(crate) fn painted_fades(
        cx: &mut VisualTestContext,
        list: Bounds<Pixels>,
    ) -> (Option<Pixels>, Option<Pixels>) {
        cx.update(|window, cx| fades_in(window, cx, list))
    }

    /// [`painted_fades`] for fades in `surface`, a palette colour other than
    /// its canvas.
    pub(crate) fn painted_fades_on(
        cx: &mut VisualTestContext,
        list: Bounds<Pixels>,
        surface: u32,
    ) -> (Option<Pixels>, Option<Pixels>) {
        cx.update(|window, _| fades_over(window, list, surface))
    }

    /// [`painted_fades`] in the frame `window` drew last.
    #[cfg(target_os = "linux")]
    fn fades_in(
        window: &Window,
        cx: &App,
        list: Bounds<Pixels>,
    ) -> (Option<Pixels>, Option<Pixels>) {
        fades_over(window, list, appearance::palette(cx).canvas)
    }

    /// The fades in `surface` the frame `window` drew last painted over the
    /// list drawn at `list`.
    fn fades_over(
        window: &Window,
        list: Bounds<Pixels>,
        surface: u32,
    ) -> (Option<Pixels>, Option<Pixels>) {
        let surface: Hsla = rgb(surface).into();
        // A gradient toward `angle` (0° the top, 180° the bottom), clear
        // where it starts and the surface where it ends.
        let toward = |angle: f32| {
            linear_gradient(
                angle,
                linear_color_stop(surface.opacity(0.), 0.),
                linear_color_stop(surface, 1.),
            )
        };
        let (up, down) = (toward(0.), toward(180.));
        let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.5);
        let scale = window.scale_factor();
        let (mut top, mut bottom) = (None, None);
        for quad in window.painted_quads() {
            let band = logical(quad.bounds, scale);
            if !near(band.left(), list.left()) || !near(band.right(), list.right()) {
                continue;
            }
            if quad.background == up && near(band.top(), list.top()) {
                assert!(top.is_none(), "one fade along {list:?}'s top");
                top = Some(band.size.height);
            } else if quad.background == down && near(band.bottom(), list.bottom()) {
                assert!(bottom.is_none(), "one fade along {list:?}'s bottom");
                bottom = Some(band.size.height);
            }
        }
        (top, bottom)
    }
}
