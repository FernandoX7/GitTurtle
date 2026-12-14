pub(crate) use gitturtle_preview_ui::lfs_download::*;
pub(crate) use gitturtle_worker::preview_targets;

use crate::native_accessibility::text as label;
use crate::*;
use gitturtle_core::{LfsDownloadPlan, LfsDownloadTarget, WriteCommand};
use gpui_kit::prelude::FluentBuilder as _;

/// A window's LFS downloads: the form open, the caller whose form last
/// opened its confirmation, the caller whose download runs, and how the last
/// one ended.
#[derive(Default)]
pub struct Downloads {
    form: Option<WeakEntity<LfsDownloadForm>>,
    confirming: Option<Asker>,
    running: Option<Asker>,
    ended: Option<(Asker, Option<SharedString>)>,
}

impl Downloads {
    /// Who asked for the download that runs.
    pub fn running(&self) -> Option<Asker> {
        self.running
    }

    /// `asker`, the rewritten-series review, closed or was released: a
    /// download it asked for that still runs is handed over to Compare,
    /// whose preview, kept as the write began where Compare showed the
    /// object it fetches ([`GitTurtle::lfs_download_begins`]), its end reads
    /// again, and a confirmation it opened runs for Compare. Left to the
    /// review, its end reached no one, so Compare, showing the same file,
    /// kept "not downloaded" after a success.
    pub fn left(&mut self, asker: Asker) {
        if self.running == Some(asker) {
            self.running = Some(Asker::Compare);
        }
        if self.confirming == Some(asker) {
            self.confirming = None;
        }
        if self.ended.as_ref().is_some_and(|(by, _)| *by == asker) {
            self.ended = None;
        }
    }

    /// How the download `asker` asked for last ended: `Some(None)` where it
    /// succeeded, `Some(Some(words))` with the failure's words.
    pub fn ended(&self, asker: Asker) -> Option<Option<SharedString>> {
        self.ended
            .as_ref()
            .filter(|(by, _)| *by == asker)
            .map(|(_, failure)| failure.clone())
    }
}

impl GitTurtle {
    /// What the failing sides of the shown text say above it, where they say
    /// it nowhere else: Rendered and Diagrams say it in the side's own place,
    /// so the line would say it twice and take the comparison's room. A
    /// download could not help, so none of them offers one.
    pub(super) fn lfs_failure_sentence(&self) -> Option<String> {
        let Some(Content::Text {
            lfs_failed,
            markdown,
            diagrams,
            ..
        }) = self.content.as_deref()
        else {
            return None;
        };
        let own_words = (self.text_mode == TextMode::Markdown && markdown.is_some())
            || (self.text_mode == TextMode::Diagrams && diagrams.is_some());
        if own_words {
            return None;
        }
        let names = if self.is_quick_source() {
            ["Source", "Source"]
        } else {
            ["Before", "After"]
        };
        side_failures_line(*lfs_failed, names)
    }

    /// The line above the comparison, where the failing sides say it there:
    /// a child of Compare's own column, which gives way first; a Download
    /// row beside it keeps its height and the comparison keeps one row.
    pub(super) fn render_lfs_failure_line(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let sentence = self.lfs_failure_sentence()?;
        let ring = self.focus_ring.clone();
        let key = comparison_key(self.selected_file.and_then(|index| self.files.get(index)));
        Some(
            self.lfs_failure_line
                .render(key, sentence, Some(&ring), window, cx),
        )
    }

    fn lfs_download_targets(&self) -> Vec<(usize, LfsDownloadTarget)> {
        let Some(file) = self.selected_file.and_then(|index| self.files.get(index)) else {
            return Vec::new();
        };
        self.content
            .as_deref()
            .map_or_else(Vec::new, |content| preview_targets(content, file))
    }

    /// Whether the shown file has a side to download: its row keeps its
    /// height, so the comparison gives way to it rather than cover it.
    pub(super) fn lfs_download_offered(&self) -> bool {
        !self.lfs_download_targets().is_empty()
    }

    /// What Compare's Download row is built from now, besides its column
    /// and its form ([`CompareRow`]).
    pub(super) fn lfs_download_row(&self) -> CompareRow {
        CompareRow::new(
            self.lfs_download_targets(),
            self.is_quick_source(),
            self.lfs_failure_sentence().is_some(),
            (
                self.operation_busy.is_some(),
                self.operation_shown().is_some(),
            ),
        )
    }

    /// Compare's Download row, its buttons' word given way where `short`.
    pub(super) fn render_lfs_download_actions(
        &self,
        column: Pixels,
        short: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let CompareRow {
            targets,
            quick_source,
            line_above,
            busy,
            ..
        } = self.lfs_download_row();
        let owner = cx.entity().downgrade();
        download_row(
            targets,
            quick_source,
            line_above,
            short,
            column,
            busy,
            // Its header shows the download's progress and Cancel.
            None,
            move |_, target, window, cx| {
                Self::open_lfs_download_from(&owner, target, Asker::Compare, window, cx);
            },
            window,
            cx,
        )
    }

    /// A download of `target`'s object begins: it runs for the caller
    /// whose form opened its confirmation, and Compare's preview, which the
    /// end reads again if still shown and the download ended for Compare
    /// ([`Self::lfs_download_ends`]), is kept where Compare asked, or where
    /// Compare shows that pointer as its file's old or new object, for a
    /// review closed meanwhile to hand the download over to
    /// ([`Downloads::left`]). Only the caller that asked reads again: a
    /// download the review asked for once read Compare's unchanged file
    /// again too. Only that caller's last outcome is forgotten: another's
    /// stays for it to read, so one caller's start never erases another's
    /// outcome (decision, 2026-11-10: a review's failure that ended in the
    /// update in which Compare's download started was cleared before the
    /// review read it, and the review read its file again as after a
    /// success, the failure lost).
    pub(super) fn lfs_download_begins(
        &mut self,
        target: Option<&LfsDownloadTarget>,
    ) -> Option<crate::workspace::LfsView> {
        let asker = self
            .lfs_downloads
            .confirming
            .take()
            .unwrap_or(Asker::Compare);
        self.lfs_downloads.running = Some(asker);
        if self
            .lfs_downloads
            .ended
            .as_ref()
            .is_some_and(|(by, _)| *by == asker)
        {
            self.lfs_downloads.ended = None;
        }
        let file = self.selected_file.and_then(|index| self.files.get(index))?;
        let object = target.and_then(|target| target.blob_oid.as_ref());
        let shows_object = object.is_some_and(|oid| {
            file.old_oid.as_ref() == Some(oid) || file.new_oid.as_ref() == Some(oid)
        });
        (asker == Asker::Compare || shows_object)
            .then(|| (file.clone(), self.mode, self.generation))
    }

    /// The running download's write ends, having failed with `failure`'s
    /// words or succeeded: the caller that asked reads how, and Compare's
    /// `selection`, kept as it began, is what the end reads again where the
    /// download ended for Compare, as one a closed review left does.
    pub(super) fn lfs_download_ends(
        &mut self,
        failure: Option<SharedString>,
        selection: Option<crate::workspace::LfsView>,
    ) -> Option<crate::workspace::LfsView> {
        let asker = self.lfs_downloads.running.take()?;
        self.lfs_downloads.ended = Some((asker, failure));
        selection.filter(|_| asker == Asker::Compare)
    }

    /// Whether a press asks the window for a download that it accepts,
    /// opening a form: a press it refuses records nothing
    /// ([`Self::open_lfs_download`]).
    pub(super) fn open_lfs_download_from(
        owner: &WeakEntity<Self>,
        target: LfsDownloadTarget,
        asker: Asker,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        owner
            .update(cx, |owner, cx| {
                owner.open_lfs_download(target, asker, window, cx)
            })
            .unwrap_or(false)
    }

    /// Starts a download's write as `write_from` does once `asker`'s
    /// confirmation is accepted, for a test, which cannot run Git LFS: the
    /// window busy with its label and its Cancel, the write held.
    #[cfg(test)]
    pub(crate) fn simulate_lfs_download(
        &mut self,
        asker: Asker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<crate::workspace::LfsView> {
        self.simulate_lfs_download_of(asker, None, window, cx)
    }

    /// [`Self::simulate_lfs_download`] of `target`'s object.
    #[cfg(test)]
    pub(crate) fn simulate_lfs_download_of(
        &mut self,
        asker: Asker,
        target: Option<&LfsDownloadTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<crate::workspace::LfsView> {
        self.lfs_downloads.confirming = Some(asker);
        let selection = self.lfs_download_begins(target);
        self.operation_busy = Some(DOWNLOAD_OBJECT);
        let _ = self.begin_operation_control(window, cx);
        cx.notify();
        selection
    }

    /// Gives the open form a plan for its object from `remote`, as its
    /// source read does where Git LFS runs, for a test, which cannot run
    /// it: the plan stands in for a reviewed one, and its write refuses
    /// before any command runs.
    #[cfg(test)]
    pub(crate) fn stand_in_plan(&self, remote: &str, cx: &mut App) {
        let form = self
            .lfs_downloads
            .form
            .as_ref()
            .and_then(WeakEntity::upgrade)
            .expect("the form is open");
        form.update(cx, |form, cx| {
            form.cancel();
            form.error = None;
            form.plan = Some(LfsDownloadPlan::stand_in(form.target.clone(), remote));
            cx.notify();
        });
    }

    /// Ends the write [`Self::simulate_lfs_download`] started, failing
    /// with `failure` or succeeding, as `write_from`'s end does.
    #[cfg(test)]
    pub(crate) fn simulate_lfs_download_end(
        &mut self,
        failure: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.simulate_lfs_download_end_with(failure, None, window, cx);
    }

    /// [`Self::simulate_lfs_download_end`] of a write that kept Compare's
    /// `selection` as it began, returning what its end reads again.
    #[cfg(test)]
    pub(crate) fn simulate_lfs_download_end_with(
        &mut self,
        failure: Option<&str>,
        selection: Option<crate::workspace::LfsView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<crate::workspace::LfsView> {
        self.operation_busy = None;
        self.finish_operation_control(window, cx);
        let selection = self.lfs_download_ends(failure.map(SharedString::from), selection);
        cx.notify();
        selection
    }

    pub(super) fn open_lfs_download(
        &mut self,
        target: LfsDownloadTarget,
        asker: Asker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // A second press finds the form open and does nothing: two clicks
        // delivered before any frame opened two identical forms.
        let open = self
            .lfs_downloads
            .form
            .as_ref()
            .is_some_and(|form| form.upgrade().is_some());
        if self.operation_busy.is_some() || open {
            return false;
        }
        let Some(repo) = self.repository.clone() else {
            return false;
        };
        let owner = cx.entity().downgrade();
        let remote = self.remote_name.read(cx).value().trim().to_owned();
        let remotes = self
            .remotes
            .iter()
            .map(|remote| remote.name.clone())
            .collect();
        let form = cx.new(|cx| {
            LfsDownloadForm::new(owner, repo, (target, asker), remote, remotes, window, cx)
        });
        form.update(cx, |this, cx| this.prepare(window, cx));
        self.lfs_downloads.form = Some(form.downgrade());
        #[cfg(test)]
        FORMS_OPENED.set(FORMS_OPENED.get() + 1);
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            let submit = form.clone();
            let cancel = form.clone();
            let shown = form.clone();
            // In the dialog's content, as the profile form is: the form takes
            // what the cap leaves it and scrolls the rest, revealing the
            // control Tab moves onto, with the ring's room below it, which
            // the footer's gap gives back. In the dialog's own scrolling
            // body, at 18 pt in a 461 × 490 window, the form was taller than
            // what the cap left, so that body cut Read configured source's
            // ring at its foot and revealed nothing.
            dialog
                .title(native_accessibility::dialog_title(
                    "lfs-download-title",
                    "Download an LFS preview",
                ))
                .width(appearance::dialog_width(px(650.), window))
                .max_h(appearance::dialog_max_height(window))
                .gap(crate::tags::DIALOG_FOOTER_GAP - appearance::button_ring_room(cx))
                .content(move |content, _, _| content.min_h_0().child(shown.clone()))
                .footer(crate::tags::dialog_footer(
                    "Review download",
                    Some("Cancel"),
                ))
                .on_ok(move |_, window, cx| {
                    submit.update(cx, |this, cx| this.review(window, cx));
                    false
                })
                .on_cancel(move |_, _, cx| {
                    cancel.update(cx, |this, _| this.cancel());
                    true
                })
        });
        true
    }
}

struct LfsDownloadForm {
    owner: WeakEntity<GitTurtle>,
    repo: GitRepository,
    target: LfsDownloadTarget,
    /// Who asked: the confirmation says where its Cancel stands.
    asker: Asker,
    remote: Entity<InputState>,
    remotes: Vec<String>,
    reader: operations::SerialExecutor,
    task: Option<Task<()>>,
    cancellation: gitturtle_core::HistoryCancellation,
    plan: Option<LfsDownloadPlan>,
    pending: bool,
    error: Option<String>,
    _subscription: Subscription,
    /// The form's scroll, which reveals the control Tab moves onto.
    body: crate::focus_reveal::FocusReveal,
}
impl Drop for LfsDownloadForm {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}
impl LfsDownloadForm {
    fn new(
        owner: WeakEntity<GitTurtle>,
        repo: GitRepository,
        // The object to download, and who asked for it.
        (target, asker): (LfsDownloadTarget, Asker),
        remote: String,
        remotes: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let remote = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(remote)
                .placeholder("Configured remote name")
        });
        // Return in the field goes to the dialog's default action alone,
        // which runs once per press, as the key goes down, never on a held
        // key's repeats, under X11 too: its review reads the source when
        // there is no plan. The field's own `PressEnter`, which it sends for
        // every Enter key-down, read the source as well, so every press read
        // it twice and each repeat cancelled and began the read again, or
        // said again to choose a remote.
        let subscription = cx.subscribe_in(
            &remote,
            window,
            |this: &mut Self, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.cancel();
                    this.plan = None;
                }
                cx.notify();
            },
        );
        Self {
            owner,
            repo,
            target,
            asker,
            remote,
            remotes,
            reader: operations::SerialExecutor::new("lfs-preview-source"),
            task: None,
            cancellation: Default::default(),
            plan: None,
            pending: false,
            error: None,
            _subscription: subscription,
            body: crate::focus_reveal::FocusReveal::new(crate::focus_reveal::Trigger::Keyboard),
        }
    }
    fn cancel(&mut self) {
        self.cancellation.cancel();
        self.task = None;
        self.pending = false;
    }
    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel();
        self.plan = None;
        self.error = None;
        let remote = self.remote.read(cx).value().trim().to_owned();
        if remote.is_empty() {
            crate::tags::set_error_line(
                &mut self.error,
                "Choose a configured remote for this LFS object. Add a remote from the branch menu if this repository has none.",
                window,
                cx,
            );
            cx.notify();
            return;
        }
        self.pending = true;
        self.cancellation = Default::default();
        let cancellation = self.cancellation.clone();
        let repo = self.repo.clone();
        let target = self.target.clone();
        let response = self.reader.submit_read(move || {
            gitturtle_core::run_cancellable_inspection(cancellation, || {
                repo.lfs_download_plan(&target, &remote)
            })
        });
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "LFS source inspection was interrupted. Read the source again."
                ))
            });
            let _ = this.update_in(cx, |this, window, cx| {
                this.pending = false;
                match result {
                    Ok(plan) => this.plan = Some(plan),
                    Err(error) => crate::tags::set_error_line(
                        &mut this.error,
                        format!("{error:#}"),
                        window,
                        cx,
                    ),
                };
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let Some(plan) = self.plan.clone() else {
            self.prepare(window, cx);
            return;
        };
        let asker = self.asker;
        let _ = self.owner.update(cx, |owner, cx| {
            if owner.path.as_deref() != Some(this_path(&self.repo)) || owner.operation_busy.is_some() { crate::tags::set_error_line(&mut self.error, "The repository changed or another operation started. Reopen this download after it finishes.", window, cx); cx.notify(); return; }
            window.close_dialog(cx);
            // The write this confirmation starts runs for who asked.
            owner.lfs_downloads.confirming = Some(asker);
            owner.confirm_git_write("Download selected LFS object".into(), format!("File: {}\nObject: sha256:{}\nSize: {}\nRemote: {}\n{}\n\nThis explicit transfer fetches only this object's pointer. Git LFS uses your configured credentials and SSH host verification. {}\n\nGitTurtle verifies the object's SHA-256 and size before previewing it. Working files and the index remain unchanged; no checkout, smudge, prune, or push is performed.", plan.target.path.display(), plan.oid, crate::counted(plan.size, "byte", "bytes"), plan.remote, plan.source, asker.cancel_place()), DOWNLOAD_OBJECT, WriteCommand::DownloadLfs(Arc::new(plan)), window, cx);
        });
    }
}

fn this_path(repo: &GitRepository) -> &std::path::Path {
    repo.path()
}

impl Render for LfsDownloadForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let pointer = gitturtle_preview::detect_lfs_pointer(&self.target.pointer);
        // The remotes and Read configured source, ghost Buttons at the
        // dialog's text edge, stand the label or icon of each line's first
        // on that edge, their frames their pull before it (DESIGN.md, "One
        // left edge"); the form keeps the pull with the ring's room on its
        // left, and the ring's room on its right, given back through its
        // margins, so its clip cuts neither them nor the field's ring. It
        // keeps the ring's room above and below its controls too, given
        // back through its margin, and a wrapper keeps the room below them
        // inside the dialog's clip.
        let room = appearance::button_ring_room(cx);
        let lead = crate::ghost_pull(window) + room;
        // A control Tab moves onto scrolls into view with its ring's room
        // (`focus_reveal`).
        self.body.reveal(window, cx);
        let field = self.remote.read(cx).focus_handle(cx);
        let read = self.body.focus("read-lfs-source", cx);
        let remotes: Vec<_> = (0..self.remotes.len().min(12))
            .map(|index| self.body.focus(("lfs-source-remote", index), cx))
            .collect();
        let cue = crate::tags::ScrollCue::revealing(&self.body, room);
        // At most 450 px, and never more than the whole dialog's cap, its
        // title and footer included: a loose bound only. What holds the
        // body to the room the cap leaves it is the `min_h_0` chain from
        // the dialog's content down to this list, which shrinks it to that
        // room and scrolls the rest.
        let cap = px(450.).min(appearance::dialog_max_height(window));
        div().flex().flex_col().min_h_0().pb(room).child(cue.list(div().on_children_prepainted(cue.observe(self.body.observe())).id("lfs-download-review-content").flex().flex_col().gap_3().max_h(cap + room * 2.).min_h_0().overflow_y_scroll().track_scroll(self.body.scroll()).p(room).m(-room).pl(lead).ml(-lead)
            .child(label("lfs-download-file", format!("File: {}", self.target.path.display())).text_size(appearance::ui_text(13.)))
            .when_some(pointer.as_ref(), |element, pointer| element.child(label("lfs-download-object", format!("sha256:{}\n{}", pointer.oid, crate::counted(pointer.size, "byte", "bytes"))).text_size(appearance::ui_text(12.))))
            .child(label("lfs-download-source-label", "Choose the configured source").text_size(appearance::ui_text(12.)))
            // Reported from a wrapper of its own: a list that tracks its
            // scroll hands its own children's bounds to the scroll handle,
            // not to its `on_children_prepainted`.
            .child(div().flex().flex_col().on_children_prepainted(self.body.control(field, room)).child(Input::new(&self.remote).aria_label("Git LFS download remote")))
            .child(crate::edge_row(window).on_children_prepainted(self.body.controls(remotes.iter().cloned().map(Some).collect(), room)).children(self.remotes.iter().take(12).zip(&remotes).enumerate().map(|(index, (name, focus))| { let name = name.clone(); crate::edge_button(("lfs-source-remote", index), name.clone()).track_focus(focus).debug_selector(move || format!("lfs-source-remote-{index}")).disabled(self.pending).on_click(cx.listener(move |this, _, window, cx| { this.remote.update(cx, |input, cx| input.set_value(name.clone(), window, cx)); this.prepare(window, cx); })) })))
            .child(crate::edge_row(window).on_children_prepainted(self.body.controls(vec![Some(read.clone())], room)).child(button("read-lfs-source", "Read configured source", "refresh", false).track_focus(&read).debug_selector(|| "read-lfs-source".into()).flex_shrink(1.).disabled(self.pending).on_click(cx.listener(|this, _, window, cx| this.prepare(window, cx)))))
            .when(self.pending, |element| element.child(label("lfs-source-loading", "Resolving the selected pointer, Git LFS tooling, and configured source…").text_size(appearance::ui_text(12.))))
            .when_some(self.plan.as_ref(), |element, plan| element.child(label("lfs-source-resolved", plan.source.clone()).text_size(appearance::ui_text(12.))))
            .children(self.error.as_ref().map(|error| crate::tags::error_line("lfs-download-error", error, Some(appearance::ui_text(12.)), window, cx).text_color(rgb(p.warning))))
            .child(label("lfs-download-limit", "Normal browsing stays passive. This action is limited to one object up to 32 MiB; decoder and memory limits still apply. No credentials are stored in this form.").text_size(appearance::ui_text(12.)).text_color(rgb(p.muted))), "lfs-download-scrollbar").min_h_0())
    }
}

#[cfg(test)]
mod held_return_tests {
    use super::*;
    use crate::branch_actions::tests::{REPEATS, enter};
    use crate::tags::tests::{draw, tagged_repository, window};
    use ::core::prelude::v1::test;
    use std::{cell::RefCell, rc::Rc};

    /// A held Return in the LFS download's source field reads the source,
    /// or asks for a remote, once per press, under X11 too: with no remote
    /// named the form says to choose one once per press, and with a remote
    /// the repository does not configure it reads the source once and says
    /// why it failed, the key's repeats (`REPEATS`) reading nothing more,
    /// each waited out until the form's reader has answered; after the
    /// key-up a new press is answered again. Each answer is an alert, by
    /// its generation. The field's own `PressEnter` read the source as well
    /// as the dialog's default action, whose review reads it when there is
    /// no plan: every press read it twice, or asked twice, and each repeat
    /// cancelled the read and began it again, or asked again.
    #[gpui::test]
    async fn a_held_return_in_the_lfs_source_field_reads_once_per_press(
        cx: &mut gpui::TestAppContext,
    ) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        // The form each opening builds.
        let opened: Rc<RefCell<Option<WeakEntity<LfsDownloadForm>>>> = Rc::default();
        let _opened = cx.update(|_, cx| {
            let opened = opened.clone();
            cx.observe_new(move |_: &mut LfsDownloadForm, _, cx| {
                *opened.borrow_mut() = Some(cx.entity().downgrade());
            })
        });
        let target = LfsDownloadTarget {
            path: "assets/large.bin".into(),
            blob_oid: None,
            pointer: format!(
                "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 12\n",
                "a".repeat(64)
            )
            .into_bytes(),
        };
        // The generation of the latest alert the window draws.
        let alerts = |cx: &mut VisualTestContext| match crate::copy_feedback::tests::alerted(cx) {
            Some((ElementId::NamedInteger(_, generation), _)) => generation,
            other => panic!("an alert is drawn: {other:?}"),
        };
        for (case, remote) in [("no remote", ""), ("a remote not configured", "nowhere")] {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.remote_name
                        .update(cx, |input, cx| input.set_value(remote, window, cx));
                    app.open_lfs_download(
                        target.clone(),
                        crate::lfs_download::Asker::Compare,
                        window,
                        cx,
                    )
                })
            });
            let form = opened
                .borrow_mut()
                .take()
                .and_then(|form| form.upgrade())
                .expect("the form opens");
            // The form's reader answers, and its answer lands.
            let lands = |cx: &mut VisualTestContext| {
                form.read_with(cx, |form, _| form.reader.drain());
                cx.run_until_parked();
                draw(cx);
            };
            lands(cx);
            cx.update(|window, cx| {
                let field = form.read(cx).remote.read(cx).focus_handle(cx);
                field.focus(window, cx);
            });
            draw(cx);
            for press in ["the first press", "a new press after the key-up"] {
                let after = alerts(cx) + 1;
                enter(cx, Some(false));
                lands(cx);
                assert_eq!(alerts(cx), after, "{case}, {press}: answered once");
                for (repeat, events) in REPEATS {
                    for down in events {
                        enter(cx, *down);
                    }
                    lands(cx);
                    cx.update(|window, cx| {
                        assert!(window.has_active_dialog(cx), "{case}, {repeat}");
                        let form = form.read(cx);
                        assert!(!form.pending, "{case}, {repeat}: nothing is read");
                        assert!(
                            form.remote.read(cx).focus_handle(cx).is_focused(window),
                            "{case}, {repeat}: focus stays in the field"
                        );
                    });
                    assert_eq!(
                        alerts(cx),
                        after,
                        "{case}, {repeat}: nothing more is read or said"
                    );
                }
                enter(cx, None);
                draw(cx);
            }
            cx.update(|window, cx| window.close_dialog(cx));
            draw(cx);
        }
    }
}
