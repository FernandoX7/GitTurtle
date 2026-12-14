//! A retained native commit-series inspector and a separate reviewed lease push.
use crate::*;
#[cfg(test)]
use gitturtle_core::RewriteReview;
use gpui_kit::component::WindowExt;
use std::rc::Rc;
#[cfg(test)]
use std::sync::Arc;

#[cfg(test)]
pub(crate) use gitturtle_recovery_ui::rewrite_review::{
    NOT_SHOWN, READING, UNREVIEWABLE, painted_actions,
};
pub(crate) use gitturtle_recovery_ui::rewrite_review::{SeriesBrowser, build_series_dialog};

impl GitTurtle {
    pub(super) fn open_rewrite_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_series_review(window, cx);
    }

    /// Opens the rewritten series' review, as [`Self::open_rewrite_review`]
    /// does, and returns it, which a test waits on for its read
    /// (`focus_ring::sweep::Opened`).
    pub(super) fn open_series_review(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<SeriesBrowser>> {
        if self.operation_busy.is_some() || self.page != AppPage::Repository {
            return None;
        }
        let repo = self.repository.clone()?;
        let host: Rc<dyn gitturtle_recovery_ui::RecoveryHost> =
            Rc::new(crate::recovery::AppRecoveryHost(cx.entity().downgrade()));
        let remote = self.remote_name.read(cx).value().trim().to_owned();
        let branch = self.remote_branch.read(cx).value().trim().to_owned();
        let form = cx.new(|cx| SeriesBrowser::new(host, repo, remote, branch, window, cx));
        open_series_dialog(form.clone(), window, cx);
        #[cfg(test)]
        OPENED.with(|opened| opened.replace(Some(form.downgrade())));
        Some(form)
    }
}

#[cfg(test)]
thread_local! {
    /// The review opened last, for a test that opens it as a person does,
    /// from the palette, whose command keeps no handle to it.
    static OPENED: std::cell::RefCell<Option<WeakEntity<SeriesBrowser>>> =
        const { std::cell::RefCell::new(None) };
}

/// The review opened since this was last asked, if it is still open.
#[cfg(test)]
pub(crate) fn take_opened() -> Option<Entity<SeriesBrowser>> {
    OPENED.with(|opened| opened.take()?.upgrade())
}

/// The focus sweep (`focus_ring::sweep`) walks the rewritten series' review,
/// and the width walk (`width_walk`) reads it, once its series has been
/// read. The read runs on the review's own thread, which neither
/// `run_until_parked` nor the drain of the app's executor waits for: a walk
/// that began while it ran read "Reading captured local history…" with
/// Refresh series disabled, which the reply then replaced.
#[cfg(test)]
impl crate::focus_ring::sweep::Opened for Option<Entity<SeriesBrowser>> {
    fn finish(self, cx: &mut gpui::VisualTestContext) {
        let Some(review) = self else {
            return;
        };
        // Every read the review submitted has answered once its thread
        // drains, and the reply lands on this thread when it next runs.
        review.read_with(cx, |review, _| review.metadata.drain());
        cx.executor().run_until_parked();
        assert!(
            review.read_with(cx, |review, _| !review.pending),
            "the rewritten series' read lands"
        );
    }
}

/// Opens the series review's dialog around `form`.
fn open_series_dialog(form: Entity<SeriesBrowser>, window: &mut Window, cx: &mut App) {
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        build_series_dialog(dialog, form.clone(), window, cx)
    });
}

/// Presses Check publication destination… in a series review of `app`'s
/// repository that names only its worktree, for the regression of the reads
/// a check's end runs in `page_navigation::tests`. The check needs a
/// remote the fixture has none of, so Git refuses it as soon as it runs.
#[cfg(test)]
pub(crate) fn check_publication(app: &Entity<GitTurtle>, window: &mut Window, cx: &mut App) {
    let repo = app.read(cx).repository.clone().expect("a repository");
    let review = RewriteReview {
        root: repo.path().to_owned(),
        branch: "main".into(),
        base: String::new(),
        original_head: String::new(),
        rewritten_head: String::new(),
        original: Vec::new(),
        rewritten: Vec::new(),
        rows: Vec::new(),
    };
    let host: Rc<dyn gitturtle_recovery_ui::RecoveryHost> =
        Rc::new(crate::recovery::AppRecoveryHost(app.downgrade()));
    let browser =
        cx.new(|cx| SeriesBrowser::new(host, repo, "origin".into(), "main".into(), window, cx));
    browser.update(cx, |browser, cx| {
        browser.review = Some(Arc::new(review));
        browser.check_remote(window, cx);
    });
}

#[cfg(test)]
#[path = "rewrite_review_tests/mod.rs"]
mod tests;
