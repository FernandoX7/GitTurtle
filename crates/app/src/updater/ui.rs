//! Application-integrated entry points for the updater banner and Update
//! Review modal dialog (`gitturtle-updater-ui`).

use gpui_kit::component::{WindowExt, dialog::DialogKind};
use gpui_kit::*;

use crate::appearance;
use crate::{GitTurtle, native_accessibility, tags};

use super::AppUpdater;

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
        super::ensure_host();
        let body = gitturtle_updater_ui::prepare_update_review_dialog(cx);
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
    /// above the active page body.
    pub(crate) fn render_updater_banner(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let snap = AppUpdater::snapshot(cx);
        let app = cx.entity();
        gitturtle_updater_ui::render_updater_banner_from_snapshot(
            &snap,
            window,
            move |window, cx| {
                app.update(cx, |this, cx| {
                    this.open_update_review_dialog(window, cx);
                });
            },
            cx,
        )
    }
}
