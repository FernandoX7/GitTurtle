//! Shared `GithubHost` test harness and GPUI helpers for `gitturtle-github-ui`.

use crate::{
    BoxedOperation, BoxedReply, GithubHost, MarkdownPreparer, Panel, RequestKind, open_panel_dialog,
};
use gitturtle_core::{GitRepository, HistoryCancellation, OperationControl, RevisionComparison};
use gitturtle_ui::appearance::{self, ThemeChoice, ThemeChoiceExt as _, palette};
use gitturtle_ui::copy_feedback;
use gitturtle_ui::focus_ring::{FocusRing, painted_outlines};
use gitturtle_ui::operations::SerialExecutor;
use gitturtle_ui::text_layout::shaped_width;
use gpui_kit::component::Root;
use gpui_kit::*;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

gpui_kit::actions!(gitturtle_github_ui_test, [HoldMenuFocus]);

/// Recorded PR checkout request made through [`GithubHost::checkout_pr_branch`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckoutCall {
    pub worktree: PathBuf,
    pub remote: String,
    pub number: u64,
    pub local_branch: String,
    pub expected_head_sha: String,
    pub expected_github_repo: Option<String>,
}

/// Standalone [`GithubHost`] implementation for `Panel` tests.
#[derive(Clone)]
pub struct TestGithubHost {
    pub host_entity: Option<EntityId>,
    pub operations: SerialExecutor,
    pub preferences_writer: SerialExecutor,
    pub shared_preferences_writer: SerialExecutor,
    pub focus_ring: FocusRing,
    pub modal_return: Rc<RefCell<Option<FocusHandle>>>,
    pub remote_name: Rc<RefCell<String>>,
    pub linux_note_dismissed: Rc<Cell<bool>>,
    pub submit_refusal: Rc<Cell<Option<&'static str>>>,
    pub cancelled_locals: Rc<RefCell<Vec<HistoryCancellation>>>,
    pub comparisons_shown: Rc<RefCell<Vec<(PathBuf, RevisionComparison)>>>,
    pub checkout_calls: Rc<RefCell<Vec<CheckoutCall>>>,
    pub markdown_preparer: Option<MarkdownPreparer>,
}

impl TestGithubHost {
    pub fn new(focus_ring: FocusRing) -> Self {
        let preferences_writer = SerialExecutor::new("test preferences writer");
        Self {
            host_entity: None,
            operations: SerialExecutor::new("test github operations"),
            shared_preferences_writer: preferences_writer.clone(),
            preferences_writer,
            focus_ring,
            modal_return: Rc::new(RefCell::new(None)),
            remote_name: Rc::new(RefCell::new("origin".to_owned())),
            linux_note_dismissed: Rc::new(Cell::new(false)),
            submit_refusal: Rc::new(Cell::new(None)),
            cancelled_locals: Rc::new(RefCell::new(Vec::new())),
            comparisons_shown: Rc::new(RefCell::new(Vec::new())),
            checkout_calls: Rc::new(RefCell::new(Vec::new())),
            markdown_preparer: None,
        }
    }
}

impl GithubHost for TestGithubHost {
    fn host_entity_id(&self) -> Option<EntityId> {
        self.host_entity
    }

    fn operations(&self, _cx: &App) -> Option<SerialExecutor> {
        Some(self.operations.clone())
    }

    fn preferences_writer(&self, _cx: &App) -> Option<SerialExecutor> {
        Some(self.preferences_writer.clone())
    }

    fn shared_preferences_writer(&self, _cx: &mut App) -> SerialExecutor {
        self.shared_preferences_writer.clone()
    }

    fn submit_github_request(
        &self,
        _kind: RequestKind,
        _repository: PathBuf,
        operation: BoxedOperation,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Result<(OperationControl, BoxedReply), Option<&'static str>> {
        if let Some(reason) = self.submit_refusal.get() {
            return Err(Some(reason));
        }
        let control = OperationControl::default();
        let op_control = control.clone();
        let rx = self.operations.submit(move || operation(op_control));
        Ok((control, rx))
    }

    fn cancel_with_operation(&self, local: HistoryCancellation, _cx: &mut App) {
        self.cancelled_locals.borrow_mut().push(local);
    }

    fn focus_ring(&self, _cx: &App) -> Option<FocusRing> {
        Some(self.focus_ring.clone())
    }

    fn modal_return(&self, _window: &Window, _cx: &mut App) -> Option<FocusHandle> {
        self.modal_return.borrow().clone()
    }

    fn show_revision_comparison(
        &self,
        worktree: &Path,
        comparison: RevisionComparison,
        _window: &mut Window,
        _cx: &mut App,
    ) {
        self.comparisons_shown
            .borrow_mut()
            .push((worktree.to_path_buf(), comparison));
    }

    fn remote_name(&self, _cx: &App) -> String {
        self.remote_name.borrow().clone()
    }

    fn checkout_pr_branch(
        &self,
        worktree: &Path,
        remote: String,
        number: u64,
        local_branch: String,
        expected_head_sha: String,
        expected_github_repo: Option<String>,
        _window: &mut Window,
        _cx: &mut App,
    ) {
        self.checkout_calls.borrow_mut().push(CheckoutCall {
            worktree: worktree.to_path_buf(),
            remote,
            number,
            local_branch,
            expected_head_sha,
            expected_github_repo,
        });
    }

    fn linux_plaintext_keyring_note_dismissed(&self, _cx: &App) -> bool {
        self.linux_note_dismissed.get()
    }

    fn dismiss_linux_plaintext_keyring_note(&self, _window: &mut Window, _cx: &mut App) {
        self.linux_note_dismissed.set(true);
    }

    fn markdown_preparer(&self) -> Option<MarkdownPreparer> {
        self.markdown_preparer
    }
}

/// Host view mounted inside `gpui_kit::component::Root` for standalone `Panel` tests.
pub struct TestHostView {
    pub focus: FocusHandle,
    pub focus_ring: FocusRing,
    pub host: TestGithubHost,
    pub repo: GitRepository,
    pub branch: String,
    pub operations: SerialExecutor,
    pub preferences_writer: SerialExecutor,
}

impl TestHostView {
    pub fn new(repo: GitRepository, branch: String, cx: &mut Context<Self>) -> Self {
        let focus_ring = FocusRing::default();
        let mut host = TestGithubHost::new(focus_ring.clone());
        host.host_entity = Some(cx.entity_id());
        let focus = cx.focus_handle();
        *host.modal_return.borrow_mut() = Some(focus.clone());
        let operations = host.operations.clone();
        let preferences_writer = host.preferences_writer.clone();
        Self {
            focus,
            focus_ring,
            host,
            repo,
            branch,
            operations,
            preferences_writer,
        }
    }

    pub fn apply_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        ThemeChoice::Midnight.apply(Some(window), cx);
    }

    pub fn open_github(&self, window: &mut Window, cx: &mut App) -> Entity<Panel> {
        open_panel_dialog(
            Rc::new(self.host.clone()),
            self.repo.clone(),
            self.branch.clone(),
            window,
            cx,
        )
    }

    pub fn new_panel(
        app: &Entity<Self>,
        repo: GitRepository,
        branch: String,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Panel> {
        let host = Rc::new(app.read(cx).host.clone());
        cx.new(|cx| Panel::new(host, repo, branch, window, cx))
    }
}

impl Render for TestHostView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.focus_ring.begin_frame(window, cx);
        div()
            .id("test-github-host-view")
            .size_full()
            .track_focus(&self.focus)
            .child(self.focus_ring.pointer_listener())
            .children(copy_feedback::announcement(window, cx))
            .children(copy_feedback::alert_announcement(window, cx))
    }
}

pub fn init_test_app(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.on_action(|_: &HoldMenuFocus, _| {});
        cx.bind_keys([
            KeyBinding::new("tab", HoldMenuFocus, Some("PopupMenu")),
            KeyBinding::new("shift-tab", HoldMenuFocus, Some("PopupMenu")),
        ]);
        crate::review::init(cx);
    });
}

pub fn prepare_window(cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        ThemeChoice::Midnight.apply(None, cx);
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    draw(cx, 2);
}

pub fn interface_size(cx: &mut VisualTestContext, interface: u8) {
    cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
    draw(cx, 2);
}

pub fn fixture_identity(repository: &Path) {
    for args in [
        &["config", "user.name", "Fixture"][..],
        &["config", "user.email", "fixture@example.invalid"][..],
    ] {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(repository)
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env(
                gitturtle_core::test_fixture::FSYNC_NONE_ENV.0,
                gitturtle_core::test_fixture::FSYNC_NONE_ENV.1,
            )
            .output()
            .expect("git config must run");
        assert!(
            output.status.success(),
            "git config failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

pub fn fixture_repository(path: &Path) -> GitRepository {
    gitturtle_core::test_fixture::init_fixture_repo(path).expect("fixture repo");
    GitRepository::open(path).expect("open fixture repo")
}

/// Guard matching `crates/app`'s `hold_quiet_reads_for_test` (no-op when hosted without `GitTurtle`).
pub struct HoldQuietReads;

pub fn hold_quiet_reads_for_test() -> HoldQuietReads {
    HoldQuietReads
}

pub fn draw(cx: &mut VisualTestContext, count: usize) {
    gitturtle_ui::scroll_cue::settling::reset();
    for _ in 0..count {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
        cx.executor().run_until_parked();
    }
}

pub fn frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.executor().run_until_parked();
}

pub fn enter(cx: &mut VisualTestContext, down: Option<bool>) {
    let keystroke = Keystroke::parse("enter").expect("a keystroke");
    let input = match down {
        Some(is_held) => PlatformInput::KeyDown(KeyDownEvent {
            keystroke,
            is_held,
            prefer_character_input: false,
        }),
        None => PlatformInput::KeyUp(KeyUpEvent { keystroke }),
    };
    cx.update(|window, cx| window.dispatch_event(input, cx));
}

pub const REPEATS: [(&str, &[Option<bool>]); 4] = [
    ("an X11 repeat", &[Some(false)]),
    ("another X11 repeat", &[Some(false)]),
    ("a release and its press", &[None, Some(false)]),
    ("a held repeat", &[Some(true)]),
];

pub fn text_mark() -> Hsla {
    hsla(0.123, 0.987, 0.456, 0.004)
}

pub fn assert_phrases_whole(
    cx: &mut VisualTestContext,
    selector: &'static str,
    text: &str,
    size: Pixels,
    at: &str,
) -> usize {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{at}: {selector}"));
    let mark = gpui_kit::Background::from(text_mark());
    let (scale, quads) = cx.update(|window, _| (window.scale_factor(), window.painted_quads()));
    let logical = |value: gpui_kit::ScaledPixels| px(value.0 / scale);
    // Each line's top, left and right.
    let mut lines: Vec<(Pixels, Pixels, Pixels)> = Vec::new();
    for quad in quads.iter().filter(|quad| quad.background == mark) {
        let (left, top) = (logical(quad.bounds.left()), logical(quad.bounds.top()));
        let (right, bottom) = (logical(quad.bounds.right()), logical(quad.bounds.bottom()));
        if left < bounds.left() - px(0.5)
            || right > bounds.right() + px(0.5)
            || top < bounds.top() - px(0.5)
            || bottom > bounds.bottom() + px(0.5)
        {
            continue;
        }
        match lines.iter_mut().find(|line| (line.0 - top).abs() < px(0.5)) {
            Some(line) => {
                line.1 = line.1.min(left);
                line.2 = line.2.max(right);
            }
            None => lines.push((top, left, right)),
        }
    }
    assert!(!lines.is_empty(), "{at}: {selector} drew no text");
    let parts: Vec<&str> = text.split(" · ").collect();
    let runs: Vec<(String, Pixels)> = cx.update(|window, _| {
        let mut runs = Vec::new();
        for start in 0..parts.len() {
            for end in start..parts.len() {
                let mut run = parts[start..=end].join(" · ");
                if end + 1 < parts.len() {
                    run.push_str(" ·");
                }
                for run in [run.clone(), format!("{run} ")] {
                    let width = shaped_width(&run, size, FontWeight::NORMAL, window);
                    runs.push((run, width));
                }
            }
        }
        runs
    });
    // Layout puts each phrase's edges on device pixels, so a line of several phrases can
    // be a pixel or two wider than its run shaped whole; runs that differ by a word differ
    // by far more than this.
    let slack = size / 4.;
    for &(top, left, right) in &lines {
        let width = right - left;
        assert!(
            runs.iter().any(|(_, run)| (width - *run).abs() < slack),
            "{at}: {selector}'s line at {top:?} is {width:?} wide, which no run of whole \
             phrases is: it breaks inside a phrase. Lines {lines:?}, runs {runs:?}"
        );
    }
    lines.len()
}

pub fn quads(cx: &mut VisualTestContext) -> Vec<(Bounds<Pixels>, Quad)> {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .map(|quad| {
                let bounds = Bounds::new(
                    point(
                        px(quad.bounds.origin.x.as_f32() / scale),
                        px(quad.bounds.origin.y.as_f32() / scale),
                    ),
                    size(
                        px(quad.bounds.size.width.as_f32() / scale),
                        px(quad.bounds.size.height.as_f32() / scale),
                    ),
                );
                (bounds, quad)
            })
            .collect()
    })
}

pub fn dialog_frame(cx: &mut VisualTestContext) -> (Bounds<Pixels>, Pixels) {
    let p = cx.update(|_, cx| palette(cx));
    let dialog_bg: gpui::Background = Hsla::from(rgb(p.panel)).into();
    let frame = quads(cx)
        .into_iter()
        .filter(|(_, quad)| quad.background == dialog_bg)
        .max_by(|(a, _), (b, _)| {
            (a.size.width.as_f32() * a.size.height.as_f32())
                .total_cmp(&(b.size.width.as_f32() * b.size.height.as_f32()))
        })
        .map(|(bounds, _)| bounds)
        .expect("dialog frame quad");
    let scale = cx.update(|window, _| window.scale_factor());
    (frame, px(scale))
}

pub fn ringed(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    let Some(bounds) = cx.debug_bounds(selector) else {
        return false;
    };
    let p = cx.update(|_, cx| palette(cx));
    let ring = Hsla::from(rgb(p.accent));
    painted_outlines(cx, ring).into_iter().any(|outline| {
        outline.whole
            && (outline.bounds.left().as_f32() - bounds.left().as_f32()).abs() <= 4.0
            && (outline.bounds.top().as_f32() - bounds.top().as_f32()).abs() <= 4.0
            && (outline.bounds.right().as_f32() - bounds.right().as_f32()).abs() <= 4.0
            && (outline.bounds.bottom().as_f32() - bounds.bottom().as_f32()).abs() <= 4.0
    })
}

pub fn outlined(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    let Some(bounds) = cx.debug_bounds(selector) else {
        return false;
    };
    let p = cx.update(|_, cx| palette(cx));
    let accent = Hsla::from(rgb(p.accent));
    let border = Hsla::from(rgb(p.border));
    painted_outlines(cx, accent)
        .into_iter()
        .chain(painted_outlines(cx, border))
        .any(|outline| {
            (outline.bounds.left().as_f32() - bounds.left().as_f32()).abs() <= 6.0
                && (outline.bounds.top().as_f32() - bounds.top().as_f32()).abs() <= 6.0
                && (outline.bounds.right().as_f32() - bounds.right().as_f32()).abs() <= 6.0
                && (outline.bounds.bottom().as_f32() - bounds.bottom().as_f32()).abs() <= 6.0
        })
}

pub fn repository_window_in<'a>(
    path: &Path,
    cx: &'a mut TestAppContext,
) -> (
    Entity<TestHostView>,
    Entity<Root>,
    Entity<Panel>,
    &'a mut VisualTestContext,
) {
    cx.executor().allow_parking();
    let repo = fixture_repository(path);
    init_test_app(cx);
    let captured_view: Rc<RefCell<Option<Entity<TestHostView>>>> = Default::default();
    let captured_panel: Rc<RefCell<Option<Entity<Panel>>>> = Default::default();
    let out_view = captured_view.clone();
    let out_panel = captured_panel.clone();
    let (root, cx) = cx.add_window_view(move |window, cx| {
        let panel_repo = repo.clone();
        let host_view = cx.new(|cx| TestHostView::new(repo, "main".into(), cx));
        let host = host_view.read(cx).host.clone();
        let panel = open_panel_dialog(Rc::new(host), panel_repo, "main".into(), window, cx);
        *out_view.borrow_mut() = Some(host_view.clone());
        *out_panel.borrow_mut() = Some(panel);
        Root::new(host_view, window, cx)
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    draw(cx, 3);
    let host_view = captured_view.borrow().clone().expect("host view");
    let panel = captured_panel.borrow().clone().expect("panel");
    (host_view, root, panel, cx)
}

#[cfg(test)]
pub fn repository_window(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<TestHostView>,
    Entity<Root>,
    Entity<Panel>,
    &mut VisualTestContext,
) {
    gitturtle_prefs::preferences::fresh_test_settings_directory();
    let fixture = tempfile::tempdir().expect("tempdir");
    let (host_view, root, panel, cx) = repository_window_in(fixture.path(), cx);
    (fixture, host_view, root, panel, cx)
}

#[cfg(test)]
pub fn review_panel(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<TestHostView>,
    Entity<Panel>,
    &mut VisualTestContext,
) {
    let (fixture, host_view, _root, panel, cx) = repository_window(cx);
    let pull = gitturtle_github::review::fixture_pull(false);
    let captured = pull.capture(
        gitturtle_github::Repository::parse("gitturtle-fixture/native-review")
            .expect("fixture repository"),
    );
    let files = gitturtle_github::Client(
        gitturtle_github::review::UiTransport::open(false, false).expect("fixture transport"),
    )
    .files(&captured, 1, &OperationControl::default())
    .expect("fixture files");
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.account = Some("fixture".into());
            panel.review.fixture = true;
            panel.pull = Some(pull);
            panel.receive_file_page(files);
            panel.change_section(crate::review::Section::Files, window, cx);
            panel.select_review_file(0, window, cx);
        });
    });
    draw(cx, 4);
    (fixture, host_view, panel, cx)
}

#[cfg(test)]
pub fn shaped_code_font(
    cx: &mut TestAppContext,
    container: impl Fn(AnyElement, &App) -> AnyElement + 'static,
) -> Font {
    struct Probe<F>(F, Rc<RefCell<Option<Font>>>);
    impl<F: Fn(AnyElement, &App) -> AnyElement + 'static> Render for Probe<F> {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let seen = self.1.clone();
            let probe = canvas(
                move |_, window, _| *seen.borrow_mut() = Some(window.text_style().font()),
                |_, _, _, _| {},
            )
            .w(px(1.))
            .h(px(1.));
            (self.0)(probe.into_any_element(), cx)
        }
    }
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::global_mut(cx).mono_font_family = "Desktop Mono".into();
    });
    let seen = Rc::new(RefCell::new(None));
    let probe = Probe(container, seen.clone());
    let (_, cx) = cx.add_window_view(move |_, _| probe);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    seen.borrow().clone().expect("the probe painted")
}

#[cfg(test)]
pub fn styled_test_window(
    cx: &mut TestAppContext,
    style: impl FnOnce(Root) -> Root + 'static,
) -> (
    tempfile::TempDir,
    Entity<TestHostView>,
    &mut VisualTestContext,
) {
    cx.executor().allow_parking();
    gitturtle_prefs::preferences::fresh_test_settings_directory();
    let fixture = tempfile::tempdir().expect("tempdir");
    let repo = fixture_repository(fixture.path());
    init_test_app(cx);
    let captured: Rc<RefCell<Option<Entity<TestHostView>>>> = Default::default();
    let out = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let host_view = cx.new(|cx| TestHostView::new(repo, "main".into(), cx));
        *out.borrow_mut() = Some(host_view.clone());
        style(Root::new(host_view, window, cx))
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    draw(cx, 3);
    let host_view = captured.borrow().clone().expect("host view");
    (fixture, host_view, cx)
}

#[cfg(test)]
pub fn styled_test_window_from<'a>(
    cx: &'a mut TestAppContext,
    fast_import: &[u8],
    style: impl FnOnce(Root) -> Root + 'static,
) -> (
    tempfile::TempDir,
    Entity<TestHostView>,
    &'a mut VisualTestContext,
) {
    cx.executor().allow_parking();
    gitturtle_prefs::preferences::fresh_test_settings_directory();
    let fixture = tempfile::tempdir().expect("tempdir");
    gitturtle_core::test_fixture::import_fast_import_repo(fixture.path(), fast_import)
        .expect("import fast-import fixture");
    let repo = GitRepository::open(fixture.path()).expect("open fixture repo");
    init_test_app(cx);
    let captured: Rc<RefCell<Option<Entity<TestHostView>>>> = Default::default();
    let out = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let host_view = cx.new(|cx| TestHostView::new(repo, "main".into(), cx));
        *out.borrow_mut() = Some(host_view.clone());
        style(Root::new(host_view, window, cx))
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    draw(cx, 3);
    let host_view = captured.borrow().clone().expect("host view");
    (fixture, host_view, cx)
}
