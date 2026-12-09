//! Non-modal updater status/consent banners and accessible Update Review modal
//! dialog (`docs/updater.md` Section 2).

use std::time::{SystemTime, UNIX_EPOCH};

use gitturtle_updater::{
    AvailableUpdate, InstallOrigin, SemVer, UpdaterState as EngineState, WEBSITE_URL,
    validate_release_notes_page_url,
};
use gpui_kit::component::{
    Disableable, WindowExt,
    button::{Button, ButtonVariants},
    dialog::{Cancel, DialogKind},
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::appearance::{self, CodeFont as _, palette};
use crate::focus_reveal::{FocusReveal, Trigger};
use crate::native_accessibility::LiveRegion as _;
use crate::{GitTurtle, build_info, button, copy_feedback, icon, native_accessibility, tags};

use super::{AppUpdater, UpdaterSnapshot, format_bytes, format_last_checked, sanitize_ui_text};

/// Key context on in-body Update Review action buttons so pressing Enter
/// triggers that button once per physical key press rather than invoking the
/// dialog footer's `Close` binding (`Confirm`).
const UPDATER_DIALOG_ACTION_KEYS: &str = "GitTurtleUpdaterDialogAction";

#[derive(Default)]
struct UpdaterDialogBindings;
impl Global for UpdaterDialogBindings {}

fn bind_updater_dialog_keys(cx: &mut App) {
    if cx.try_global::<UpdaterDialogBindings>().is_some() {
        return;
    }
    cx.set_global(UpdaterDialogBindings);
    cx.bind_keys([KeyBinding::new(
        "enter",
        gpui_kit::NoAction,
        Some(UPDATER_DIALOG_ACTION_KEYS),
    )]);
}

/// Current wall-clock Unix timestamp in seconds (clamped to `0` if before the
/// Unix epoch). Performs no blocking I/O.
#[must_use]
pub(crate) fn current_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

fn sanitize_text(text: &str) -> String {
    sanitize_ui_text(text)
}

/// Returns `Some(url)` only when `update.version` is strict SemVer and
/// `update.release_notes_url` passes [`validate_release_notes_page_url`].
pub(super) fn safe_release_notes_url(update: &AvailableUpdate) -> Option<String> {
    SemVer::parse_strict(&update.version).ok()?;
    validate_release_notes_page_url(&update.release_notes_url, &update.version).ok()?;
    Some(update.release_notes_url.clone())
}

fn on_single_enter(
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut App,
    action: impl FnOnce(&mut Window, &mut App),
) {
    if event.keystroke.key != "enter" || event.keystroke.modifiers.modified() {
        return;
    }
    if !event.is_held && !gpui_kit::base::enter_press_is_repeat(window, cx) {
        action(window, cx);
    }
    cx.stop_propagation();
}

impl GitTurtle {
    /// Entry point for `Check for Updates…` from the menu bar, Linux Main Menu,
    /// command palette, and Settings.
    pub(crate) fn check_for_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let snap = AppUpdater::snapshot(cx);
        if snap.draining_for_restart {
            return;
        }
        if snap.uses_sparkle {
            if snap.store_corrupt.is_some() {
                self.open_update_review_dialog(window, cx);
            } else {
                AppUpdater::check_for_updates_manual(cx);
            }
            return;
        }
        if snap.can_check_manually && !snap.state.is_busy() {
            AppUpdater::check_for_updates_manual(cx);
        }
        self.open_update_review_dialog(window, cx);
    }

    /// Opens the reactive, keyboard-accessible Software Updates review modal.
    pub(crate) fn open_update_review_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        native_accessibility::dismiss_menus_for_overlay(window, cx);
        bind_updater_dialog_keys(cx);
        let app = cx.entity();
        let initial_revision = AppUpdater::snapshot(cx).revision_count;
        let body = cx.new(|cx| {
            let subscription = cx.observe(&app, |this: &mut UpdateReviewBody, _, cx| {
                let current_revision = AppUpdater::snapshot(cx).revision_count;
                if current_revision != this.last_revision {
                    this.last_revision = current_revision;
                    cx.notify();
                }
            });
            UpdateReviewBody {
                body: FocusReveal::new(Trigger::Keyboard),
                last_revision: initial_revision,
                _app_observer: subscription,
            }
        });
        window.open_alert_dialog(cx, move |dialog, window, _| {
            dialog
                .kind(DialogKind::Dialog)
                .title("Software Updates")
                .width(appearance::dialog_width(appearance::ui_size(520.), window))
                .max_h(appearance::dialog_max_height(window))
                .content({
                    let body = body.clone();
                    move |content, _, _| content.min_h_0().child(body.clone())
                })
                .footer(tags::dialog_dismiss_footer("Close"))
        });
    }

    /// Renders at most one non-modal, accessible `Role::Status` updater banner
    /// above the active page body, in strict priority order:
    /// 1. Draining active work for restart / quit.
    /// 2. Second-launch automatic check consent prompt.
    /// 3. Verified update staged for install on quit.
    /// 4. Available update (or managed package-manager update notice).
    pub(crate) fn render_updater_banner(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let snap = AppUpdater::snapshot(cx);
        let p = palette(cx);
        let stacked = window.viewport_size().width < appearance::ui_size(560.);

        if let EngineState::Installing { update } = &snap.state {
            let text: SharedString =
                format!("Installing GitTurtle {}…", sanitize_text(&update.version)).into();
            return Some(render_banner_shell(
                "updater-banner-installing",
                p.selected,
                p.accent,
                p.border,
                stacked,
                status_line(text),
                Vec::new(),
            ));
        }

        if snap.draining_for_restart
            || matches!(snap.state, EngineState::WaitingForGitWrites { .. })
        {
            let text: SharedString = "Finishing active work before restarting to update…".into();
            return Some(render_banner_shell(
                "updater-banner-draining",
                p.selected,
                p.accent,
                p.border,
                stacked,
                native_accessibility::recorded(
                    div()
                        .id("updater-banner-status")
                        .debug_selector(|| "updater-banner-status".into())
                        .role(Role::Status)
                        .polite()
                        .aria_label(text.clone())
                        .aria_value(text.clone())
                        .min_w_0()
                        .text_size(appearance::ui_text(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(text),
                )
                .into_any_element(),
                vec![
                    tags::bordered_in_place(
                        button("updater-banner-cancel", "Cancel", "", false),
                        appearance::ui_size(crate::LABEL_INSET),
                    )
                    .debug_selector(|| "updater-banner-cancel".into())
                    .on_click(|_, _, cx| AppUpdater::cancel_active_operation(cx))
                    .into_any_element(),
                ],
            ));
        }

        if snap.show_consent_prompt {
            let heading: SharedString = "Check for GitTurtle updates automatically?".into();
            let detail: SharedString = "Checks once every 24 hours. Zero telemetry.".into();
            let spoken: SharedString = format!("{heading} {detail}").into();
            return Some(render_banner_shell(
                "updater-banner-consent",
                p.panel,
                p.text,
                p.border,
                stacked,
                native_accessibility::recorded(
                    div()
                        .id("updater-banner-status")
                        .debug_selector(|| "updater-banner-status".into())
                        .role(Role::Status)
                        .polite()
                        .aria_label(spoken.clone())
                        .aria_value(spoken)
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .min_w_0()
                                .text_size(appearance::ui_text(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.text))
                                .child(heading),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .text_size(appearance::ui_text(11.))
                                .text_color(rgb(p.muted))
                                .child(detail),
                        ),
                )
                .into_any_element(),
                vec![
                    button("updater-consent-allow", "Check Automatically", "", false)
                        .primary()
                        .debug_selector(|| "updater-consent-allow".into())
                        .on_click(|_, _, cx| AppUpdater::set_consent(true, cx))
                        .into_any_element(),
                    tags::bordered_in_place(
                        button("updater-consent-dismiss", "Not Now", "", false),
                        appearance::ui_size(crate::LABEL_INSET),
                    )
                    .debug_selector(|| "updater-consent-dismiss".into())
                    .on_click(|_, _, cx| AppUpdater::dismiss_consent_prompt(cx))
                    .into_any_element(),
                ],
            ));
        }

        if let Some((ver, build)) = &snap.ready_on_quit
            && snap.banner_dismissed_build != Some(*build)
        {
            let text: SharedString = format!(
                "GitTurtle {} is ready to install on quit",
                sanitize_text(ver)
            )
            .into();
            let uses_sparkle = snap.uses_sparkle;
            return Some(render_banner_shell(
                "updater-banner-ready",
                p.selected,
                p.accent,
                p.border,
                stacked,
                status_line(text),
                vec![
                    tags::bordered_in_place(
                        button("updater-banner-review", "Review…", "", false),
                        appearance::ui_size(crate::LABEL_INSET),
                    )
                    .debug_selector(|| "updater-banner-review".into())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if uses_sparkle {
                            AppUpdater::check_for_updates_manual(cx);
                        } else {
                            this.open_update_review_dialog(window, cx);
                        }
                    }))
                    .into_any_element(),
                    button("updater-banner-dismiss", "Dismiss", "", false)
                        .debug_selector(|| "updater-banner-dismiss".into())
                        .on_click(|_, _, cx| AppUpdater::dismiss_banner(cx))
                        .into_any_element(),
                ],
            ));
        }

        let available = match &snap.state {
            EngineState::Available(update)
            | EngineState::ManagedByPackageManager { update, .. } => Some(update),
            _ => None,
        };
        if let Some(update) = available
            && snap.banner_dismissed_build != Some(update.build)
        {
            let text: SharedString =
                format!("GitTurtle {} is available", sanitize_text(&update.version)).into();
            let uses_sparkle = snap.uses_sparkle;
            return Some(render_banner_shell(
                "updater-banner-available",
                p.selected,
                p.accent,
                p.border,
                stacked,
                status_line(text),
                vec![
                    tags::bordered_in_place(
                        button("updater-banner-review", "Review…", "", false),
                        appearance::ui_size(crate::LABEL_INSET),
                    )
                    .debug_selector(|| "updater-banner-review".into())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if uses_sparkle {
                            AppUpdater::check_for_updates_manual(cx);
                        } else {
                            this.open_update_review_dialog(window, cx);
                        }
                    }))
                    .into_any_element(),
                    button("updater-banner-dismiss", "Dismiss", "", false)
                        .debug_selector(|| "updater-banner-dismiss".into())
                        .on_click(|_, _, cx| AppUpdater::dismiss_banner(cx))
                        .into_any_element(),
                ],
            ));
        }

        None
    }
}

fn status_line(text: SharedString) -> AnyElement {
    native_accessibility::recorded(
        div()
            .id("updater-banner-status")
            .debug_selector(|| "updater-banner-status".into())
            .role(Role::Status)
            .polite()
            .aria_label(text.clone())
            .aria_value(text.clone())
            .min_w_0()
            .text_size(appearance::ui_text(12.))
            .font_weight(FontWeight::MEDIUM)
            .child(text),
    )
    .into_any_element()
}

fn render_banner_shell(
    selector: &'static str,
    bg_hex: u32,
    fg_hex: u32,
    border_hex: u32,
    stacked: bool,
    status: AnyElement,
    actions: Vec<AnyElement>,
) -> AnyElement {
    div()
        .id(selector)
        .debug_selector(move || selector.into())
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .px_4()
        .py_2()
        .bg(rgb(bg_hex))
        .text_color(rgb(fg_hex))
        .border_b_1()
        .border_color(rgb(border_hex))
        .flex()
        .when(stacked, |row| row.flex_col().items_start().gap_2())
        .when(!stacked, |row| {
            row.flex_wrap()
                .items_center()
                .justify_between()
                .gap_x_3()
                .gap_y_2()
        })
        .child(
            div()
                .min_w_0()
                .when(stacked, |el| el.w_full())
                .when(!stacked, |el| el.flex_1())
                .child(status),
        )
        .child(
            div()
                .max_w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .children(actions),
        )
        .into_any_element()
}

struct UpdateReviewBody {
    body: FocusReveal,
    last_revision: u64,
    _app_observer: Subscription,
}

impl UpdateReviewBody {
    fn wrap_action(
        &self,
        handle: FocusHandle,
        room: Pixels,
        control: Button,
        on_enter: impl Fn(&mut Window, &mut App) + 'static,
    ) -> AnyElement {
        div()
            .key_context(UPDATER_DIALOG_ACTION_KEYS)
            .capture_key_down(move |event: &KeyDownEvent, window, cx| {
                on_single_enter(event, window, cx, |window, cx| on_enter(window, cx));
            })
            .on_children_prepainted(self.body.control(handle.clone(), room))
            .max_w_full()
            .child(control.track_focus(&handle).max_w_full().flex_shrink(1.))
            .into_any_element()
    }

    fn render_managed_guidance(
        &self,
        origin: &InstallOrigin,
        room: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let guidance = sanitize_text(&origin.guidance());
        let command = origin.update_command();
        div()
            .debug_selector(|| "update-managed-guidance".into())
            .w_full()
            .min_w_0()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.canvas))
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                native_accessibility::static_text(
                    div().id("update-managed-guidance-text").debug_selector({
                        let shown = guidance.clone();
                        move || format!("update-managed-guidance-text: {shown}")
                    }),
                    guidance.clone(),
                )
                .min_w_0()
                .text_size(appearance::ui_text(12.))
                .line_height(relative(1.45))
                .text_color(rgb(p.text))
                .child(guidance),
            )
            .when_some(command, |card, cmd| {
                let mark = copy_feedback::Mark::new("update-copy-command", cmd);
                let click_mark = mark.clone();
                let key_mark = mark.clone();
                let copy_handle = self.body.focus("update-copy-command", cx);
                let copy_btn = copy_feedback::copy_button(
                    mark,
                    "Copy command",
                    "Copy package manager update command",
                    cx,
                )
                .debug_selector(|| "update-copy-command".into())
                .on_click(move |_, window, cx| {
                    copy_feedback::copy(
                        window,
                        cx,
                        Some(click_mark.clone()),
                        "update command",
                        cmd.to_owned(),
                    );
                });
                card.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .pt_1()
                        .child(
                            div()
                                .debug_selector(move || format!("update-managed-command: {cmd}"))
                                .flex_1()
                                .min_w_0()
                                .code_font(cx)
                                .text_size(appearance::code_text())
                                .text_color(rgb(p.text))
                                .child(cmd),
                        )
                        .child(
                            self.wrap_action(copy_handle, room, copy_btn, move |window, cx| {
                                copy_feedback::copy(
                                    window,
                                    cx,
                                    Some(key_mark.clone()),
                                    "update command",
                                    cmd.to_owned(),
                                );
                            }),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_update_details(
        &self,
        update: &AvailableUpdate,
        room: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let version = sanitize_text(&update.version);
        let published = sanitize_text(&update.published_at);
        let summary = sanitize_text(&update.summary);
        let stale_note = update
            .stale_feed_note
            .as_deref()
            .map(sanitize_text)
            .filter(|s| !s.is_empty());
        let mut meta_parts = Vec::new();
        if !published.is_empty() {
            meta_parts.push(published);
        }
        if let Some(size) = update.archive_size {
            meta_parts.push(format_bytes(size));
        }
        let meta_line = (!meta_parts.is_empty()).then(|| meta_parts.join(" · "));
        let release_notes_url = safe_release_notes_url(update);

        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .debug_selector(|| "update-available-heading".into())
                    .min_w_0()
                    .text_size(appearance::ui_text(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .child(format!(
                        "GitTurtle {version} (build {}) is available",
                        update.build
                    )),
            )
            .when_some(meta_line, |col, meta| {
                col.child(
                    div()
                        .min_w_0()
                        .text_size(appearance::ui_text(11.))
                        .text_color(rgb(p.muted))
                        .child(meta),
                )
            })
            .when(!summary.is_empty(), |col| {
                col.child(
                    div()
                        .debug_selector(|| "update-available-summary".into())
                        .w_full()
                        .min_w_0()
                        .text_size(appearance::ui_text(12.))
                        .line_height(relative(1.45))
                        .text_color(rgb(p.text))
                        .child(summary),
                )
            })
            .when_some(stale_note, |col, note| {
                col.child(
                    div()
                        .min_w_0()
                        .text_size(appearance::ui_text(11.))
                        .text_color(rgb(p.warning))
                        .child(note),
                )
            })
            .when_some(release_notes_url, |col, url| {
                let notes_handle = self.body.focus("update-release-notes", cx);
                let click_url = url.clone();
                let key_url = url;
                let notes_btn = tags::bordered_in_place(
                    button("update-release-notes", "View Release Notes", "", false),
                    appearance::ui_size(crate::LABEL_INSET),
                )
                .debug_selector(|| "update-release-notes".into())
                .on_click(move |_, _, cx| cx.open_url(&click_url));
                col.child(div().pt_1().flex().flex_wrap().child(self.wrap_action(
                    notes_handle,
                    room,
                    notes_btn,
                    move |_, cx| {
                        cx.open_url(&key_url);
                    },
                )))
            })
            .into_any_element()
    }

    fn render_skip_and_remind(
        &self,
        build: u64,
        room: Pixels,
        cx: &mut Context<Self>,
    ) -> [AnyElement; 2] {
        let remind_handle = self.body.focus("update-remind-later", cx);
        let remind_btn = tags::bordered_in_place(
            button("update-remind-later", "Remind Later", "", false),
            appearance::ui_size(crate::LABEL_INSET),
        )
        .debug_selector(|| "update-remind-later".into())
        .on_click(|_, window, cx| {
            AppUpdater::remind_later(cx);
            window.dispatch_action(Box::new(Cancel), cx);
        });

        let skip_handle = self.body.focus("update-skip-version", cx);
        let skip_btn = button("update-skip-version", "Skip This Version", "", false)
            .debug_selector(|| "update-skip-version".into())
            .on_click(move |_, window, cx| {
                AppUpdater::skip_available_version(build, cx);
                window.dispatch_action(Box::new(Cancel), cx);
            });

        [
            self.wrap_action(remind_handle, room, remind_btn, |window, cx| {
                AppUpdater::remind_later(cx);
                window.dispatch_action(Box::new(Cancel), cx);
            }),
            self.wrap_action(skip_handle, room, skip_btn, move |window, cx| {
                AppUpdater::skip_available_version(build, cx);
                window.dispatch_action(Box::new(Cancel), cx);
            }),
        ]
    }

    fn render_cancel_button(&self, room: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let handle = self.body.focus("update-cancel-op", cx);
        let btn = tags::bordered_in_place(
            button("update-cancel-op", "Cancel", "", false),
            appearance::ui_size(crate::LABEL_INSET),
        )
        .debug_selector(|| "update-cancel-op".into())
        .on_click(|_, _, cx| AppUpdater::cancel_active_operation(cx));
        self.wrap_action(handle, room, btn, |_, cx| {
            AppUpdater::cancel_active_operation(cx);
        })
    }

    fn render_state_section(
        &self,
        snap: &UpdaterSnapshot,
        room: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);

        if let Some(corrupt) = &snap.store_corrupt {
            let clean_corrupt = sanitize_text(corrupt);
            let path_line = snap
                .store_path
                .as_ref()
                .map(|path| format!("File: {}", sanitize_text(&path.display().to_string())));
            let reset_error_line = snap
                .reset_error
                .as_ref()
                .map(|err| format!("Reset failed: {}", sanitize_text(err)));
            let mut spoken_parts = vec![
                "Updater state file could not be read.".to_owned(),
                format!("{clean_corrupt}."),
            ];
            if let Some(line) = &path_line {
                spoken_parts.push(line.clone());
            }
            if let Some(err_line) = &reset_error_line {
                spoken_parts.push(err_line.clone());
            }
            let spoken: SharedString = spoken_parts.join(" ").into();
            let reset_in_flight = snap.reset_in_flight;
            let reset_label = if reset_in_flight {
                "Resetting…"
            } else {
                "Reset Updater State"
            };
            let reset_handle = self.body.focus("update-reset-store", cx);
            let reset_btn = button("update-reset-store", reset_label, "", false)
                .primary()
                .disabled(reset_in_flight)
                .debug_selector(|| "update-reset-store".into())
                .on_click(move |_, _, cx| {
                    if !reset_in_flight {
                        AppUpdater::reset_corrupt_store(cx);
                    }
                });
            return div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_3()
                .child(dialog_status_region_content(
                    "update-dialog-status",
                    spoken,
                    div()
                        .debug_selector(|| "update-corrupt-notice".into())
                        .w_full()
                        .min_w_0()
                        .rounded(px(8.))
                        .bg(rgb(p.removed_background))
                        .text_color(rgb(p.removed))
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .text_size(appearance::ui_text(12.))
                        .line_height(relative(1.45))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Updater state file could not be read"),
                        )
                        .child(
                            "The existing updater-state.json file was preserved intact on disk. Automatic update checks and self-updates are paused until you inspect or reset it.",
                        )
                        .child(div().min_w_0().child(clean_corrupt))
                        .when_some(path_line, |el, line| {
                            el.child(div().min_w_0().code_font(cx).child(line))
                        })
                        .when_some(reset_error_line, |el, line| {
                            el.child(
                                div()
                                    .debug_selector(|| "update-corrupt-reset-error".into())
                                    .min_w_0()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(line),
                            )
                        }),
                ))
                .child(div().flex().flex_wrap().gap_2().child(self.wrap_action(
                    reset_handle,
                    room,
                    reset_btn,
                    move |_, cx| {
                        if !reset_in_flight {
                            AppUpdater::reset_corrupt_store(cx);
                        }
                    },
                )))
                .into_any_element();
        }

        if matches!(snap.origin, InstallOrigin::MacosDevBuild) {
            let web_handle = self.body.focus("update-open-website", cx);
            let web_btn = tags::bordered_in_place(
                button("update-open-website", "Open gitturtle.com", "", false),
                appearance::ui_size(crate::LABEL_INSET),
            )
            .debug_selector(|| "update-open-website".into())
            .on_click(|_, _, cx| cx.open_url(WEBSITE_URL));
            return div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .debug_selector(|| "update-dev-build-notice".into())
                        .text_size(appearance::ui_text(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text))
                        .child("Development build — updates disabled"),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_size(appearance::ui_text(12.))
                        .line_height(relative(1.45))
                        .text_color(rgb(p.muted))
                        .child(
                            "Unbundled development builds do not perform in-app updates. Install a signed application bundle from gitturtle.com to receive automatic updates.",
                        ),
                )
                .child(div().flex().flex_wrap().gap_2().child(self.wrap_action(
                    web_handle,
                    room,
                    web_btn,
                    |_, cx| cx.open_url(WEBSITE_URL),
                )))
                .into_any_element();
        }

        if let EngineState::Installing { update } = &snap.state {
            let label: SharedString =
                format!("Installing GitTurtle {}…", sanitize_text(&update.version)).into();
            return div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_2()
                .child(dialog_status_region("update-dialog-status", label, p.text))
                .child(
                    div()
                        .min_w_0()
                        .text_size(appearance::ui_text(12.))
                        .text_color(rgb(p.muted))
                        .child("Applying the verified update. GitTurtle will restart shortly."),
                )
                .into_any_element();
        }

        if snap.draining_for_restart
            || matches!(snap.state, EngineState::WaitingForGitWrites { .. })
        {
            let status: SharedString = "Finishing active work before restarting to update…".into();
            return div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_3()
                .child(dialog_status_region("update-dialog-status", status, p.text))
                .child(
                    div()
                        .min_w_0()
                        .text_size(appearance::ui_text(12.))
                        .line_height(relative(1.45))
                        .text_color(rgb(p.muted))
                        .child(
                            "New Git writes are paused while pending work and drafts finish saving.",
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(self.render_cancel_button(room, cx)),
                )
                .into_any_element();
        }

        match &snap.state {
            EngineState::Checking => div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_3()
                .child(dialog_status_region(
                    "update-dialog-status",
                    "Checking for updates…".into(),
                    p.text,
                ))
                .child(
                    div()
                        .min_w_0()
                        .text_size(appearance::ui_text(12.))
                        .text_color(rgb(p.muted))
                        .child(
                            "Verifying the signed release feed. Zero telemetry or system info is sent.",
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(self.render_cancel_button(room, cx)),
                )
                .into_any_element(),

            EngineState::Downloading {
                update,
                downloaded_bytes,
                total_bytes,
            } => {
                let version = sanitize_text(&update.version);
                let label: SharedString = match *total_bytes {
                    Some(total) if total > 0 => format!(
                        "Downloading GitTurtle {version} ({} of {})…",
                        format_bytes(*downloaded_bytes),
                        format_bytes(total),
                    )
                    .into(),
                    _ => format!(
                        "Downloading GitTurtle {version} ({})…",
                        format_bytes(*downloaded_bytes),
                    )
                    .into(),
                };
                let ratio = total_bytes
                    .filter(|&total| total > 0)
                    .map(|total| ((*downloaded_bytes as f32) / (total as f32)).clamp(0.0, 1.0));
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(dialog_status_region("update-dialog-status", label, p.text))
                    .when_some(ratio, |col, fraction| {
                        col.child(
                            div()
                                .w_full()
                                .h(px(6.))
                                .rounded(px(3.))
                                .bg(rgb(p.canvas))
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(fraction))
                                        .rounded(px(3.))
                                        .bg(rgb(p.accent)),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .child(self.render_cancel_button(room, cx)),
                    )
                    .into_any_element()
            }

            EngineState::Verifying { update } => {
                let label: SharedString = format!(
                    "Verifying signature and checksum for GitTurtle {}…",
                    sanitize_text(&update.version)
                )
                .into();
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(dialog_status_region("update-dialog-status", label, p.text))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .child(self.render_cancel_button(room, cx)),
                    )
                    .into_any_element()
            }

            EngineState::Installing { .. } | EngineState::WaitingForGitWrites { .. } => {
                unreachable!()
            }

            EngineState::Available(update) => {
                let details = self.render_update_details(update, room, cx);
                let [remind, skip] = self.render_skip_and_remind(update.build, room, cx);
                let can_self_update = snap.origin.can_self_update();
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(details)
                    .when(!can_self_update, |col| {
                        col.child(self.render_managed_guidance(&snap.origin, room, cx))
                    })
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .when(can_self_update, |row| {
                                let install_handle = self.body.focus("update-install-now", cx);
                                let install_btn =
                                    button("update-install-now", "Install & Restart", "", false)
                                        .primary()
                                        .debug_selector(|| "update-install-now".into())
                                        .on_click(|_, _, cx| {
                                            AppUpdater::download_and_install_now(cx);
                                        });
                                row.child(self.wrap_action(
                                    install_handle,
                                    room,
                                    install_btn,
                                    |_, cx| AppUpdater::download_and_install_now(cx),
                                ))
                            })
                            .child(remind)
                            .child(skip),
                    )
                    .into_any_element()
            }

            EngineState::ManagedByPackageManager { origin, update } => {
                let details = self.render_update_details(update, room, cx);
                let guidance = self.render_managed_guidance(origin, room, cx);
                let [remind, skip] = self.render_skip_and_remind(update.build, room, cx);
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(details)
                    .child(guidance)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(remind)
                            .child(skip),
                    )
                    .into_any_element()
            }

            EngineState::ReadyToInstall { update } => {
                let details = self.render_update_details(update, room, cx);
                let [remind, skip] = self.render_skip_and_remind(update.build, room, cx);
                let note = if snap.ready_on_quit.is_some() {
                    "This verified update is staged and will install automatically the next time you quit GitTurtle."
                } else {
                    "This verified update is staged and ready to install."
                };
                let can_install = snap.origin.can_self_update() && !snap.uses_sparkle;
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(details)
                    .child(
                        div()
                            .min_w_0()
                            .text_size(appearance::ui_text(12.))
                            .line_height(relative(1.45))
                            .text_color(rgb(p.accent))
                            .child(note),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .when(can_install, |row| {
                                let install_handle = self.body.focus("update-install-now", cx);
                                let install_btn = button(
                                    "update-install-now",
                                    "Install & Restart Now",
                                    "",
                                    false,
                                )
                                .primary()
                                .debug_selector(|| "update-install-now".into())
                                .on_click(|_, _, cx| {
                                    AppUpdater::download_and_install_now(cx);
                                });
                                row.child(self.wrap_action(
                                    install_handle,
                                    room,
                                    install_btn,
                                    |_, cx| AppUpdater::download_and_install_now(cx),
                                ))
                            })
                            .child(remind)
                            .child(skip),
                    )
                    .into_any_element()
            }

            EngineState::UpToDate {
                stale_feed_note, ..
            } => {
                let stale = stale_feed_note
                    .as_deref()
                    .map(sanitize_text)
                    .filter(|s| !s.is_empty());
                let check_handle = self.body.focus("update-check-again", cx);
                let check_btn = tags::bordered_in_place(
                    button("update-check-again", "Check Again", "", false),
                    appearance::ui_size(crate::LABEL_INSET),
                )
                .debug_selector(|| "update-check-again".into())
                .disabled(!snap.can_check_manually)
                .on_click(|_, _, cx| AppUpdater::check_for_updates_manual(cx));
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon("check", 16., p.accent))
                            .child(dialog_status_region(
                                "update-dialog-status",
                                format!("GitTurtle {} is up to date.", build_info::VERSION).into(),
                                p.text,
                            )),
                    )
                    .when_some(stale, |col, note| {
                        col.child(
                            div()
                                .min_w_0()
                                .text_size(appearance::ui_text(11.))
                                .text_color(rgb(p.warning))
                                .child(note),
                        )
                    })
                    .child(div().flex().flex_wrap().gap_2().child(self.wrap_action(
                        check_handle,
                        room,
                        check_btn,
                        |_, cx| AppUpdater::check_for_updates_manual(cx),
                    )))
                    .into_any_element()
            }

            EngineState::Error { message } => {
                let clean = sanitize_text(message);
                let spoken: SharedString = format!("Update check failed. {clean}").into();
                let retry_handle = self.body.focus("update-check-again", cx);
                let retry_btn = button("update-check-again", "Try Again", "", false)
                    .primary()
                    .debug_selector(|| "update-check-again".into())
                    .disabled(!snap.can_check_manually)
                    .on_click(|_, _, cx| AppUpdater::check_for_updates_manual(cx));
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(dialog_status_region_content(
                        "update-dialog-status",
                        spoken,
                        div()
                            .debug_selector(|| "update-error-notice".into())
                            .w_full()
                            .min_w_0()
                            .rounded(px(8.))
                            .bg(rgb(p.removed_background))
                            .text_color(rgb(p.removed))
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .text_size(appearance::ui_text(12.))
                            .line_height(relative(1.45))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Update check failed"),
                            )
                            .child(div().min_w_0().child(clean)),
                    ))
                    .child(div().flex().flex_wrap().gap_2().child(self.wrap_action(
                        retry_handle,
                        room,
                        retry_btn,
                        |_, cx| AppUpdater::check_for_updates_manual(cx),
                    )))
                    .into_any_element()
            }

            EngineState::Idle => {
                let ready = snap.ready_on_quit.as_ref();
                let summary = sanitize_text(&snap.status_summary);
                let can_install = ready.is_some() && snap.origin.can_self_update() && !snap.uses_sparkle;
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .when_some(ready, |col, (ver, build)| {
                        col.child(
                            div()
                                .min_w_0()
                                .text_size(appearance::ui_text(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.accent))
                                .child(format!(
                                    "GitTurtle {} (build {build}) is ready to install on quit.",
                                    sanitize_text(ver)
                                )),
                        )
                    })
                    .when(ready.is_none(), |col| {
                        col.child(
                            div()
                                .min_w_0()
                                .text_size(appearance::ui_text(12.))
                                .line_height(relative(1.45))
                                .text_color(rgb(p.muted))
                                .child(summary),
                        )
                    })
                    .when(!snap.origin.can_self_update(), |col| {
                        col.child(self.render_managed_guidance(&snap.origin, room, cx))
                    })
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .when(can_install, |row| {
                                let install_handle = self.body.focus("update-install-now", cx);
                                let install_btn = button(
                                    "update-install-now",
                                    "Install & Restart Now",
                                    "",
                                    false,
                                )
                                .primary()
                                .debug_selector(|| "update-install-now".into())
                                .on_click(|_, _, cx| {
                                    AppUpdater::download_and_install_now(cx);
                                });
                                row.child(self.wrap_action(
                                    install_handle,
                                    room,
                                    install_btn,
                                    |_, cx| AppUpdater::download_and_install_now(cx),
                                ))
                            })
                            .when(snap.can_check_manually, |row| {
                                let check_handle = self.body.focus("update-check-again", cx);
                                let check_btn = if can_install {
                                    tags::bordered_in_place(
                                        button("update-check-again", "Check for Updates", "", false),
                                        appearance::ui_size(crate::LABEL_INSET),
                                    )
                                } else {
                                    button("update-check-again", "Check for Updates", "", false)
                                        .primary()
                                }
                                .debug_selector(|| "update-check-again".into())
                                .on_click(|_, _, cx| AppUpdater::check_for_updates_manual(cx));
                                row.child(self.wrap_action(
                                    check_handle,
                                    room,
                                    check_btn,
                                    |_, cx| AppUpdater::check_for_updates_manual(cx),
                                ))
                            }),
                    )
                    .into_any_element()
            }
        }
    }
}

fn dialog_status_region(id: &'static str, text: SharedString, color: u32) -> AnyElement {
    native_accessibility::recorded(
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Status)
            .polite()
            .aria_label(text.clone())
            .aria_value(text.clone())
            .min_w_0()
            .text_size(appearance::ui_text(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(color))
            .child(text),
    )
    .into_any_element()
}

fn dialog_status_region_content(
    id: &'static str,
    spoken: SharedString,
    content: impl IntoElement,
) -> AnyElement {
    native_accessibility::recorded(
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Status)
            .polite()
            .aria_label(spoken.clone())
            .aria_value(spoken)
            .w_full()
            .min_w_0()
            .child(content),
    )
    .into_any_element()
}

impl Render for UpdateReviewBody {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let snap = AppUpdater::snapshot(cx);
        self.last_revision = snap.revision_count;
        let last_checked = format_last_checked(snap.last_checked_unix, current_unix_secs());
        let room = appearance::button_ring_room(cx);
        self.body.reveal(window, cx);
        let cue = tags::ScrollCue::revealing(&self.body, room);
        let state_section = self.render_state_section(&snap, room, cx);

        cue.list(
            div()
                .on_children_prepainted(cue.observe(self.body.observe()))
                .id("update-review-dialog")
                .debug_selector(|| "update-review-dialog".into())
                .w_full()
                .min_w_0()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(self.body.scroll())
                .px(room)
                .mx(-room)
                .pb(room)
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .rounded(px(8.))
                        .bg(rgb(p.canvas))
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .min_w_0()
                                        .text_size(appearance::ui_text(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(p.text))
                                        .child(format!(
                                            "Installed: GitTurtle {} (build {})",
                                            build_info::VERSION,
                                            build_info::BUILD_NUMBER
                                        )),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .px_2()
                                        .py(px(2.))
                                        .rounded(px(6.))
                                        .bg(rgb(p.selected))
                                        .text_color(rgb(p.accent))
                                        .text_size(appearance::ui_text(11.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child("Stable"),
                                ),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .text_size(appearance::ui_text(11.))
                                .text_color(rgb(p.muted))
                                .child(format!("Install: {}", snap.origin.label())),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .text_size(appearance::ui_text(11.))
                                .text_color(rgb(p.muted))
                                .child(last_checked),
                        ),
                )
                .child(state_section),
            "update-review-dialog-scrollbar",
        )
        .min_h_0()
    }
}
