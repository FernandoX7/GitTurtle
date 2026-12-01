//! Desktop text on Linux: the code font, glyph antialiasing and text scaling,
//! and the desktop's motion and contrast preferences.
//!
//! The toolkit's Linux backend always recommends subpixel (RGB stripe) glyph
//! rendering and never consults the session's font settings. That fringes on
//! panels without a horizontal RGB stripe, such as WOLED and QD-OLED monitors
//! or rotated screens, and diverges from GTK 4, which renders every glyph
//! grayscale. This module reads the desktop preference through the XDG
//! settings portal, falls back to fontconfig's resolved defaults when no portal
//! answers or it does not publish GNOME's keys, and follows portal changes while the app
//! runs. Returning to a window, or a change to the user's fontconfig
//! configuration (`user_fontconfig`), refreshes the snapshot and fontconfig
//! fallback. On Wayland it also applies the desktop text scaling factor ("Large
//! Text"), where the toolkit has no DPI source; the X11 backend already scales
//! the whole window through `Xft.dpi`. Code uses the bundled DejaVu Sans Mono
//! unless Settings asks for the desktop's fontconfig `monospace` family, which
//! is looked up on the same worker, one `fc-match` at a time and for up to a
//! few seconds so that a cold fontconfig cache can answer, and used only when
//! the toolkit has loaded it and it draws at one advance. The same portal
//! session, one subscription to every namespace's changes on one ordered
//! stream under the same deadline and batch bounds, also reads the
//! appearance `reduced-motion` and `contrast` and GNOME's `reduced-motion`,
//! `high-contrast` and `enable-animations`; each snapshot carries their
//! resolved `DisplayPreferences` (`Observed::display`), which
//! `native_accessibility` keeps and applies to the toolkit's motion policy.
//! Only a text key's change runs `fc-match` again. Once the portal has
//! answered, a refresh that cannot reconnect keeps that answer and sends
//! nothing, so neither text nor motion resets while it is away. Nothing here
//! writes a setting.

use gpui_kit::AsyncApp;

#[cfg(target_os = "linux")]
mod user_fontconfig;

/// Waits for the first applied desktop snapshot. After the startup deadline,
/// launch uses the safe defaults already installed by `start`.
#[cfg(target_os = "linux")]
pub(super) struct Initial(futures::channel::oneshot::Receiver<()>);
#[cfg(not(target_os = "linux"))]
pub(super) struct Initial;

#[cfg(target_os = "linux")]
const STARTUP_WAIT: std::time::Duration = std::time::Duration::from_millis(400);

#[cfg(target_os = "linux")]
struct Observer {
    worker: Option<gpui_kit::Task<()>>,
    cancel: futures::future::AbortHandle,
    updates: Option<gpui_kit::Task<()>>,
    refresh: futures::channel::mpsc::Sender<()>,
}
#[cfg(target_os = "linux")]
impl gpui_kit::Global for Observer {}

#[cfg(target_os = "linux")]
pub(super) fn start(system_code_font: bool, cx: &mut gpui_kit::App) -> Initial {
    use futures::StreamExt as _;

    // The deadline also needs a useful first frame if the worker cannot run.
    apply(Observed::default().resolve(false), cx);
    let code_font = cx.default_global::<CodeFont>();
    if system_code_font {
        code_font.enable();
    }
    let fontconfig = portal::Fontconfig::new(code_font.generation.clone(), cx);
    let (sender, mut snapshots, latest) = portal::snapshots();
    let (refresh, requests) = futures::channel::mpsc::channel(0);
    let (ready, initial) = futures::channel::oneshot::channel();
    let scales_text = cx.compositor_name() == "Wayland";
    let executor = cx.background_executor().clone();
    let (cancel, cancellation) = futures::future::AbortHandle::new_pair();
    let follow = user_fontconfig::config_home()
        .map(|home| user_fontconfig::follow(home, refresh.clone(), executor.clone()));
    let worker = executor.clone().spawn(async move {
        let observe = portal::observe(scales_text, fontconfig, sender, requests, executor);
        let observing = async move {
            match follow {
                // Following never ends by itself; it stops with the reads it asks for.
                Some(follow) => {
                    futures::pin_mut!(observe, follow);
                    futures::future::select(observe, follow).await;
                }
                None => observe.await,
            }
        };
        let _ = Box::pin(futures::future::Abortable::new(observing, cancellation)).await;
    });
    let updates = cx.spawn(async move |cx| {
        let mut ready = Some(ready);
        while snapshots.next().await.is_some() {
            let snapshot = latest.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(snapshot) = snapshot {
                cx.update(|cx| apply(snapshot, cx));
                if let Some(ready) = ready.take() {
                    let _ = ready.send(());
                }
            }
        }
    });
    cx.set_global(Observer {
        worker: Some(worker),
        cancel,
        updates: Some(updates),
        refresh,
    });
    cx.on_app_quit(|cx| {
        let observer = cx.global_mut::<Observer>();
        observer.cancel.abort();
        observer.updates.take();
        let worker = observer.worker.take();
        async move {
            // Join cancellation before process exit, including the kill and
            // reap of a running `fc-match`, which the dropped query does at
            // once rather than at its bound. Pending D-Bus reads and signal
            // subscriptions are dropped.
            if let Some(worker) = worker {
                worker.await;
            }
        }
    })
    .detach();
    Initial(initial)
}

/// One coalesced read on focus return also handles fontconfig-only desktops
/// and a portal that was unavailable at launch, without an idle polling loop.
#[cfg(target_os = "linux")]
pub(super) fn refresh(cx: &mut gpui_kit::App) {
    if cx.has_global::<Observer>() {
        let _ = cx.global_mut::<Observer>().refresh.try_send(());
    }
}
#[cfg(not(target_os = "linux"))]
pub(super) fn refresh(_cx: &mut gpui_kit::App) {}

#[cfg(not(target_os = "linux"))]
pub(super) fn start(_system_code_font: bool, _cx: &mut gpui_kit::App) -> Initial {
    Initial
}

#[cfg(target_os = "linux")]
pub(super) async fn ready(initial: Initial, cx: &AsyncApp) {
    let timeout = cx.background_executor().timer(STARTUP_WAIT);
    futures::future::select(Box::pin(initial.0), Box::pin(timeout)).await;
}
#[cfg(not(target_os = "linux"))]
pub(super) async fn ready(_initial: Initial, _cx: &AsyncApp) {}

/// The family name of the code font bundled on Linux (`CODE_FONT_FACES`).
/// It has no contextual alternates, and its only standard ligature is Arabic
/// lam-alef, which its required ligatures (`rlig`) form anyway, so code text in
/// it needs no font features
/// ([`code_font_features_for`](crate::appearance::code_font_features_for)).
pub(crate) const BUNDLED_CODE_FAMILY: &str = "DejaVu Sans Mono";

/// DejaVu Sans Mono 2.37 (`assets/fonts/dejavu-sans-mono`). The toolkit's Linux
/// text system matches family names exactly and ignores fontconfig aliases, so
/// a session without the installed family (Arch and Omarchy by default) drew
/// code in a proportional interface font.
#[cfg(target_os = "linux")]
const CODE_FONT_FACES: [&[u8]; 4] = [
    include_bytes!("../../../assets/fonts/dejavu-sans-mono/DejaVuSansMono.ttf"),
    include_bytes!("../../../assets/fonts/dejavu-sans-mono/DejaVuSansMono-Bold.ttf"),
    include_bytes!("../../../assets/fonts/dejavu-sans-mono/DejaVuSansMono-Oblique.ttf"),
    include_bytes!("../../../assets/fonts/dejavu-sans-mono/DejaVuSansMono-BoldOblique.ttf"),
];

/// IBM Plex Sans 3.005 (`assets/fonts/ibm-plex-sans`): the four weights the
/// interface draws, and the italics Markdown emphasis needs. Without the
/// installed family the toolkit fell back to the desktop's sans family at
/// weight 400, and variable families such as Adwaita Sans load as one Regular
/// face, so every interface weight drew Regular.
#[cfg(target_os = "linux")]
const INTERFACE_FONT_FACES: [&[u8]; 6] = [
    include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"),
    include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-Medium.ttf"),
    include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-SemiBold.ttf"),
    include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-Bold.ttf"),
    include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-Italic.ttf"),
    include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-BoldItalic.ttf"),
];

/// Registers the bundled code and interface fonts. Call it before any window
/// lays out text: the toolkit caches a failed family lookup for the life of the
/// process.
#[cfg(target_os = "linux")]
pub(super) fn register_bundled_fonts(cx: &gpui_kit::App) {
    if let Err(error) = cx.text_system().add_fonts(code_font_faces()) {
        eprintln!("GitTurtle could not register its bundled code font: {error:#}");
    }
    if let Err(error) = cx.text_system().add_fonts(borrowed(&INTERFACE_FONT_FACES)) {
        eprintln!("GitTurtle could not register its bundled interface font: {error:#}");
    }
}
#[cfg(not(target_os = "linux"))]
pub(super) fn register_bundled_fonts(_cx: &gpui_kit::App) {}

#[cfg(target_os = "linux")]
fn code_font_faces() -> Vec<std::borrow::Cow<'static, [u8]>> {
    borrowed(&CODE_FONT_FACES)
}

#[cfg(target_os = "linux")]
fn borrowed(faces: &[&'static [u8]]) -> Vec<std::borrow::Cow<'static, [u8]>> {
    faces
        .iter()
        .map(|face| std::borrow::Cow::Borrowed(*face))
        .collect()
}

/// Where code text comes from when Settings asks for the desktop's font.
#[cfg(target_os = "linux")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum SystemCodeFont {
    /// The setting is off.
    #[default]
    Off,
    /// Being looked up; code keeps its current font meanwhile.
    Pending,
    /// The desktop's `monospace` family, loaded and drawing at one advance.
    Loaded(gpui_kit::SharedString),
    /// Why the desktop's family is not used; code uses the bundled font.
    Unavailable(String),
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct CodeFont {
    /// 0 while the setting is off; otherwise the lookup a reply must match,
    /// so a reply for a setting since turned off, or off and on, is dropped.
    generation: std::sync::Arc<std::sync::atomic::AtomicU64>,
    next: u64,
    state: SystemCodeFont,
}
#[cfg(target_os = "linux")]
impl gpui_kit::Global for CodeFont {}

#[cfg(target_os = "linux")]
impl CodeFont {
    fn enable(&mut self) {
        self.next += 1;
        self.generation
            .store(self.next, std::sync::atomic::Ordering::Release);
        self.state = SystemCodeFont::Pending;
    }
}

/// Optional explicit code font family selected by the user in Settings on any
/// platform. Empty means fall back to the desktop monospace font (Linux, when
/// enabled) or the platform default monospace family.
#[derive(Default)]
struct CustomCodeFont(Option<gpui_kit::SharedString>);
impl gpui_kit::Global for CustomCodeFont {}

/// Sets or clears the user's explicit code font family on macOS and Linux.
/// Probes the platform text system before applying so an uninstalled or
/// cross-OS font saved in `preferences.json` falls back cleanly instead of
/// panicking GPUI on first layout.
pub(super) fn set_custom_code_font(family: &str, cx: &mut gpui_kit::App) {
    let trimmed = family.trim();
    let next = if trimmed.is_empty() {
        None
    } else {
        let installed = cx.text_system().all_font_names();
        // Headless test text systems report no installed font list; allow setting
        // in tests while probing real desktop font registries before applying.
        if !installed.is_empty() && !installed.iter().any(|name| name == trimmed) {
            None
        } else {
            Some(gpui_kit::SharedString::from(trimmed.to_owned()))
        }
    };
    let slot = cx.default_global::<CustomCodeFont>();
    if slot.0 == next {
        return;
    }
    slot.0 = next;
    #[cfg(target_os = "linux")]
    {
        if sync_code_font(cx) {
            cx.refresh_windows();
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        use gpui_kit::component::Theme;
        let resolved = cx
            .try_global::<CustomCodeFont>()
            .and_then(|custom| custom.0.clone())
            .unwrap_or_else(|| crate::mono().into());
        if Theme::global(cx).mono_font_family != resolved {
            Theme::global_mut(cx).mono_font_family = resolved;
            Theme::sync_base(cx);
            cx.refresh_windows();
        }
    }
}

/// The family code text is drawn in. Other platforms keep the toolkit's.
#[cfg(target_os = "linux")]
fn code_font_family(cx: &gpui_kit::App) -> gpui_kit::SharedString {
    if let Some(family) = cx
        .try_global::<CustomCodeFont>()
        .and_then(|custom| custom.0.as_ref())
    {
        return family.clone();
    }
    match cx.try_global::<CodeFont>() {
        Some(CodeFont {
            state: SystemCodeFont::Loaded(family),
            ..
        }) => family.clone(),
        _ => crate::mono().into(),
    }
}

/// What Settings shows beside its switch.
#[cfg(target_os = "linux")]
pub(super) fn system_code_font(cx: &gpui_kit::App) -> SystemCodeFont {
    cx.try_global::<CodeFont>()
        .map(|font| font.state.clone())
        .unwrap_or_default()
}

/// Settings' switch. Off restores the bundled font at once. On looks the
/// desktop's family up on the desktop-text worker, which looks again whenever
/// a window regains focus, so a changed desktop font follows.
#[cfg(target_os = "linux")]
pub(super) fn set_system_code_font(enabled: bool, cx: &mut gpui_kit::App) {
    let font = cx.default_global::<CodeFont>();
    let on = font.generation.load(std::sync::atomic::Ordering::Acquire) != 0;
    if enabled == on {
        return;
    }
    if enabled {
        font.enable();
        refresh(cx);
        cx.refresh_windows();
    } else {
        font.generation
            .store(0, std::sync::atomic::Ordering::Release);
        font.state = SystemCodeFont::Off;
        sync_code_font(cx);
        cx.refresh_windows();
    }
}
/// Puts [`code_font_family`] on the toolkit theme and re-derives the kit's
/// base theme and text defaults from it. A theme change keeps the family,
/// since no theme config names one. Returns whether the family changed.
#[cfg(target_os = "linux")]
fn sync_code_font(cx: &mut gpui_kit::App) -> bool {
    use gpui_kit::component::Theme;
    let family = code_font_family(cx);
    if Theme::global(cx).mono_font_family == family {
        return false;
    }
    Theme::global_mut(cx).mono_font_family = family;
    Theme::sync_base(cx);
    true
}

#[cfg(target_os = "linux")]
fn apply(snapshot: DesktopText, cx: &mut gpui_kit::App) {
    let mut changed = crate::appearance::set_desktop_text_scale(snapshot.text_scale, cx);
    if cx.text_rendering_mode() != snapshot.rendering {
        cx.set_text_rendering_mode(snapshot.rendering);
        changed = true;
    }
    if let Some((generation, found)) = snapshot.code_font {
        changed |= apply_code_font(generation, found, cx);
    }
    if changed {
        cx.refresh_windows();
    }
    // `native_accessibility` keeps the desktop's latest display preferences
    // and stays the one place that sets the toolkit's motion policy; windows
    // observe the change and pause playback.
    if crate::native_accessibility::store_desktop_preferences(snapshot.display, cx) {
        crate::native_accessibility::sync_preferences(cx);
    }
}

#[cfg(target_os = "linux")]
fn apply_code_font(
    generation: u64,
    found: Result<gpui_kit::SharedString, String>,
    cx: &mut gpui_kit::App,
) -> bool {
    let font = cx.default_global::<CodeFont>();
    if generation == 0 || font.generation.load(std::sync::atomic::Ordering::Acquire) != generation {
        return false;
    }
    let state = match found {
        Ok(family) => SystemCodeFont::Loaded(family),
        Err(reason) => SystemCodeFont::Unavailable(reason),
    };
    let shown = font.state != state;
    font.state = state;
    sync_code_font(cx) || shown
}

/// Tests: the lookup a worker reply would carry now, as `CodeFontLookup`
/// reads it; 0 while the setting is off.
#[cfg(all(test, target_os = "linux"))]
pub(super) fn code_font_lookup_generation(cx: &mut gpui_kit::App) -> u64 {
    cx.default_global::<CodeFont>()
        .generation
        .load(std::sync::atomic::Ordering::Acquire)
}

/// Tests: the worker's reply to lookup `generation`, through the same
/// generation check and window refresh as a real reply.
#[cfg(all(test, target_os = "linux"))]
pub(super) fn answer_code_font_lookup(
    generation: u64,
    found: Result<gpui_kit::SharedString, String>,
    cx: &mut gpui_kit::App,
) -> bool {
    let changed = apply_code_font(generation, found, cx);
    if changed {
        cx.refresh_windows();
    }
    changed
}

/// Tests: how long a code font lookup may run before Settings says the
/// desktop's family is unavailable.
#[cfg(all(test, target_os = "linux"))]
pub(super) use portal::FAMILY_WAIT as CODE_FONT_WAIT;

/// Tests: runs the worker's code font lookup for the current setting with a
/// stand-in for `fc-match`, on the background executor and against a text
/// system holding the bundled faces (the test platform's loads none), and
/// answers it through [`answer_code_font_lookup`].
#[cfg(all(test, target_os = "linux"))]
pub(super) fn run_code_font_lookup(
    program: Box<dyn Fn() -> std::process::Command + Send>,
    cx: &mut gpui_kit::App,
) -> gpui_kit::Task<()> {
    let generation = cx.default_global::<CodeFont>().generation.clone();
    let mut fontconfig = portal::Fontconfig::with_program(program, generation, bundled_text());
    let executor = cx.background_executor().clone();
    let lookup = executor
        .clone()
        .spawn(async move { fontconfig.code_font(&executor).await });
    cx.spawn(async move |cx| {
        if let Some((generation, found)) = lookup.await {
            cx.update(|cx| answer_code_font_lookup(generation, found, cx));
        }
    })
}

/// Tests: a text system with only the bundled code faces.
#[cfg(all(test, target_os = "linux"))]
fn bundled_text() -> std::sync::Arc<gpui_kit::TextSystem> {
    let text = gpui_kit::TextSystem::new(std::sync::Arc::new(
        gpui_wgpu::CosmicTextSystem::new_without_system_fonts("IBM Plex Sans"),
    ));
    text.add_fonts(code_font_faces()).unwrap();
    std::sync::Arc::new(text)
}

/// Tests: a text system with only the bundled interface faces, which draws
/// `.SystemUIFont` as a Linux session does, to measure interface text in.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn interface_text() -> std::sync::Arc<gpui_kit::TextSystem> {
    let text = gpui_kit::TextSystem::new(std::sync::Arc::new(
        gpui_wgpu::CosmicTextSystem::new_without_system_fonts("IBM Plex Sans"),
    ));
    text.add_fonts(borrowed(&INTERFACE_FONT_FACES)).unwrap();
    std::sync::Arc::new(text)
}

/// Tests: lets real time and the test executor's clock pass together by one
/// read poll, so a real child's output reaches a query timed on that clock.
#[cfg(all(test, target_os = "linux"))]
pub(super) fn pass_real_time(executor: &gpui_kit::BackgroundExecutor) {
    std::thread::sleep(portal::READ_POLL);
    executor.advance_clock(portal::READ_POLL);
    executor.run_until_parked();
}

/// Tests: whether the child `pid` has exited and awaits its reaping. A query
/// reaps its child only as it ends, at a read poll or deadline on the test
/// clock, so while a test holds that clock, `pid` cannot name a newer process.
#[cfg(all(test, target_os = "linux"))]
pub(super) fn exited_unreaped(pid: libc::pid_t) -> bool {
    // The state follows the parenthesised command name.
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(')')
            .is_some_and(|(_, fields)| fields.trim_start().starts_with('Z'))
    })
}

/// Tests: whether `pid` has exited and been reaped: a zombie would still
/// accept signal zero.
#[cfg(all(test, target_os = "linux"))]
fn reaped(pid: libc::pid_t) -> bool {
    let Some(pid) = rustix::process::Pid::from_raw(pid) else {
        return true;
    };
    matches!(
        rustix::process::test_kill_process(pid),
        Err(rustix::io::Errno::SRCH)
    )
}

/// Tests: lets one read poll of real time pass with the test executor's
/// clock held, while a real child starts or writes its answer. A loaded host
/// can take tens of milliseconds to start one, and waiting with
/// [`pass_real_time`] would spend them from the query's bound, which runs on
/// that clock from the spawn.
#[cfg(all(test, target_os = "linux"))]
pub(super) fn pass_real_time_only(executor: &gpui_kit::BackgroundExecutor) {
    std::thread::sleep(portal::READ_POLL);
    executor.run_until_parked();
}

/// Tests: a stand-in for `fc-match`. It logs each query with its process id,
/// notes a query that starts while another runs, answers the rendering
/// defaults at once, and answers the code font query only once the test
/// supplies a family. A code font query also ends once its directory is gone,
/// so a test that fails before it answers leaves no process polling for ever.
#[cfg(all(test, target_os = "linux"))]
pub(super) struct StandIn(tempfile::TempDir);

#[cfg(all(test, target_os = "linux"))]
impl StandIn {
    const SCRIPT: &str = r#"d=$1; shift
mkdir "$d/running" 2>/dev/null || echo overlap >> "$d/overlap"
echo "$$ $*" >> "$d/log"
case "$*" in
*sans-serif) printf 'True|1' ;;
*monospace) while [ -d "$d" ] && [ ! -e "$d/family" ]; do sleep 0.005; done; cat "$d/family" 2>/dev/null ;;
esac
rmdir "$d/running""#;

    pub(super) fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    pub(super) fn program(&self) -> Box<dyn Fn() -> std::process::Command + Send> {
        let dir = self.0.path().to_owned();
        Box::new(move || {
            let mut command = std::process::Command::new("sh");
            command.args(["-c", Self::SCRIPT, "fc-match"]).arg(&dir);
            command
        })
    }

    /// Lets every code font query, running or later, answer `family`.
    pub(super) fn answer(&self, family: &str) {
        let staged = self.0.path().join("family.staged");
        std::fs::write(&staged, family).unwrap();
        std::fs::rename(staged, self.0.path().join("family")).unwrap();
    }

    /// The process id of each query started, with its last argument.
    pub(super) fn queries(&self) -> Vec<(libc::pid_t, String)> {
        std::fs::read_to_string(self.0.path().join("log"))
            .unwrap_or_default()
            .lines()
            .map(|line| {
                let (pid, args) = line.split_once(' ').unwrap();
                let pattern = args.rsplit(' ').next().unwrap().to_owned();
                (pid.parse().unwrap(), pattern)
            })
            .collect()
    }

    /// Ends a code font query left waiting: drops the directory it polls, as
    /// a test that fails before answering does.
    fn abandon(self) {
        drop(self.0);
    }

    pub(super) fn code_font_queries(&self) -> usize {
        self.queries()
            .iter()
            .filter(|(_, pattern)| pattern == "monospace")
            .count()
    }

    pub(super) fn overlapped(&self) -> bool {
        self.0.path().join("overlap").exists()
    }

    /// Whether query `count` (counting from one) has started and its process
    /// has exited, so its answer is whole in its pipe ([`exited_unreaped`])
    /// or, where the query's first read found it already exited and reaped
    /// it, already read; the next query may then have started too.
    pub(super) fn exited(&self, count: usize) -> bool {
        self.queries()
            .get(count - 1)
            .is_some_and(|(pid, _)| exited_unreaped(*pid) || reaped(*pid))
    }

    /// Whether every query's process has exited and been reaped.
    pub(super) fn reaped(&self) -> bool {
        self.queries().iter().all(|(pid, _)| reaped(*pid))
    }
}

/// The first of fontconfig's names for its `monospace` match that the toolkit
/// has loaded and that draws basic Latin at one advance. The toolkit matches
/// family names exactly and caches a failed lookup for the life of the
/// process, so a family is looked up only once `all_font_names` lists it.
#[cfg(target_os = "linux")]
fn desktop_code_font(
    text: &gpui_kit::TextSystem,
    families: &[String],
) -> Result<gpui_kit::SharedString, String> {
    let Some(first) = families.first() else {
        return Err("fontconfig names no monospace font.".into());
    };
    let loaded = text.all_font_names();
    let Some(family) = families
        .iter()
        .find(|family| loaded.iter().any(|name| name == *family))
    else {
        return Err(format!(
            "{first} is not among the fonts GitTurtle loaded; relaunch GitTurtle after installing it."
        ));
    };
    // Listed, the family resolves; `resolve_font` falls back (and panics
    // only when no fallback resolves either, as the interface text would).
    let face = text.resolve_font(&gpui_kit::font(family.clone()));
    if text
        .get_font_for_id(face)
        .is_none_or(|font| font.family.as_ref() != family)
    {
        return Err(format!("{family} could not be loaded."));
    }
    let advances = MONOSPACE_SAMPLE
        .chars()
        .map(|ch| {
            text.advance(face, gpui_kit::px(16.), ch)
                .map(|size| f32::from(size.width))
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| format!("{family} lacks basic Latin glyphs."))?;
    if !is_monospace(&advances) {
        return Err(format!("{family} is not monospace."));
    }
    Ok(family.clone().into())
}

/// Narrow, wide, digit, punctuation and space glyphs.
#[cfg(any(target_os = "linux", test))]
const MONOSPACE_SAMPLE: &str = "iWm0.| ";

#[cfg(any(target_os = "linux", test))]
fn is_monospace(advances: &[f32]) -> bool {
    // Allow up to 0.5 px variance at 16 px so Nerd Font patched variants with
    // slight hinting/subpixel rounding differences are accepted while
    // proportional fonts (e.g. `i` vs `W` differing by >5 px) are rejected.
    advances.first().is_some_and(|first| {
        *first > 0.
            && advances
                .iter()
                .all(|advance| (advance - first).abs() <= 0.5)
    })
}

/// fontconfig's `%{family}` lists one match's names, comma separated. Keep a
/// bounded few, in order, without duplicates or control characters.
#[cfg(any(target_os = "linux", test))]
fn monospace_families(output: &str) -> Vec<String> {
    let mut families: Vec<String> = Vec::new();
    for name in output.trim().split(',').map(str::trim) {
        if name.is_empty()
            || name.len() > 128
            || name.chars().any(char::is_control)
            || families.iter().any(|family| family == name)
        {
            continue;
        }
        families.push(name.to_owned());
        if families.len() == 8 {
            break;
        }
    }
    families
}

/// The session's resolved text preferences.
#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DesktopText {
    pub rendering: gpui_kit::TextRenderingMode,
    pub text_scale: f32,
    /// The desktop code font lookup and the generation it answers; `None`
    /// while the setting is off.
    pub code_font: Option<(u64, Result<gpui_kit::SharedString, String>)>,
    /// The desktop's motion and contrast preferences ([`Observed::display`]).
    pub display: crate::native_accessibility::DisplayPreferences,
}

/// Raw values as reported by the desktop; each source may be absent.
#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Observed {
    /// GNOME `font-rendering`: "automatic" (GNOME 47+ default) or "manual".
    pub font_rendering: Option<String>,
    /// GNOME `font-antialiasing`: "rgba", "grayscale" or "none".
    pub antialiasing: Option<String>,
    /// GNOME `text-scaling-factor`.
    pub text_scale: Option<f64>,
    /// fontconfig's `antialias|rgba` defaults for the generic sans family.
    pub fontconfig: Option<String>,
    /// The portal's appearance `reduced-motion`: 0 no preference, 1 reduce.
    pub reduced_motion: Option<u32>,
    /// The portal's appearance `contrast`: 0 normal, 1 higher.
    pub contrast: Option<u32>,
    /// GNOME a11y `reduced-motion` (GNOME 50 and later): "no-preference" or
    /// "reduce".
    pub gnome_reduced_motion: Option<String>,
    /// GNOME a11y `high-contrast`.
    pub high_contrast: Option<bool>,
    /// GNOME `enable-animations`; false turns animation off.
    pub enable_animations: Option<bool>,
    /// Hyprland `animations:enabled` via IPC socket; consulted when the portal
    /// `org.freedesktop.appearance reduced-motion` key is absent.
    pub hyprland_animations: Option<bool>,
    /// KDE `kcmfonts` `forceFontDPI / 96.0` fallback when GNOME's
    /// `text-scaling-factor` is absent on Wayland.
    pub kde_text_scale: Option<f64>,
}

#[cfg(any(target_os = "linux", test))]
impl Observed {
    /// Takes the first source that answers, in DESIGN.md's order: the portal's
    /// GNOME `font-rendering`, then `font-antialiasing`; then fontconfig's
    /// resolved `sans-serif` defaults, distribution defaults included; then
    /// grayscale, the one mode that cannot fringe on an unknown panel layout
    /// and matches GTK 4 on the same desktop. Text scaling applies only where the toolkit
    /// would not otherwise scale the window.
    pub(super) fn resolve(&self, scales_text: bool) -> DesktopText {
        let rendering =
            rendering_from_gnome(self.font_rendering.as_deref(), self.antialiasing.as_deref())
                .or_else(|| {
                    self.fontconfig
                        .as_deref()
                        .and_then(rendering_from_fontconfig)
                })
                .unwrap_or(gpui_kit::TextRenderingMode::Grayscale);
        let text_scale = if scales_text {
            self.text_scale
                .or(self.kde_text_scale)
                .map(crate::appearance::desktop_text_scale_value)
                .unwrap_or(1.0)
        } else {
            1.0
        };
        DesktopText {
            rendering,
            text_scale,
            code_font: None,
            display: self.display(),
        }
    }

    /// Reduces motion when any source asks for it: the portal's appearance
    /// `reduced-motion` 1, GNOME's a11y `reduced-motion` "reduce", GNOME's
    /// `enable-animations` turned off, or Hyprland's `animations:enabled`
    /// turned off when the portal `reduced-motion` key is absent. Asks for
    /// more contrast when the appearance `contrast` is 1 or GNOME's
    /// `high-contrast` is on. Any other value, an unknown number or word
    /// included, is no preference, as the settings portal specifies ("Unknown
    /// values should be treated as 0"), and so is a key the desktop lacks.
    /// Linux has no transparency preference.
    pub(super) fn display(&self) -> crate::native_accessibility::DisplayPreferences {
        crate::native_accessibility::DisplayPreferences {
            reduce_motion: self.reduced_motion == Some(1)
                || self.gnome_reduced_motion.as_deref() == Some("reduce")
                || self.enable_animations == Some(false)
                || (self.reduced_motion.is_none() && self.hyprland_animations == Some(false)),
            increase_contrast: self.contrast == Some(1) || self.high_contrast == Some(true),
            reduce_transparency: false,
        }
    }
}

/// Parses Hyprland's `j/getoption animations:enabled` JSON payload.
///
/// Hyprland 0.56+ serializes boolean options under `"bool"`; earlier releases
/// serialized them as integer `0`/`1` under `"int"`.
#[cfg(any(target_os = "linux", test))]
pub(super) fn parse_hyprland_animations_json(bytes: &[u8]) -> Option<bool> {
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    if let Some(enabled) = value.get("bool").and_then(serde_json::Value::as_bool) {
        return Some(enabled);
    }
    let enabled = value.get("int")?.as_i64()?;
    Some(enabled != 0)
}

/// Parses KDE's `kcmfonts` INI file for `[General] forceFontDPI=<dpi>` and
/// converts it to a scale factor relative to 96 DPI.
#[cfg(any(target_os = "linux", test))]
pub(super) fn parse_kcmfonts_scale(contents: &str) -> Option<f64> {
    let mut in_general = false;
    for raw in contents.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(section) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            in_general = section.trim() == "General";
            continue;
        }
        if !in_general {
            continue;
        }
        if let Some((key, value)) = line.split_once('=')
            && key.trim() == "forceFontDPI"
        {
            let dpi: f64 = value.trim().parse().ok()?;
            if dpi.is_finite() && (48.0..=480.0).contains(&dpi) {
                return Some(dpi / 96.0);
            }
            return None;
        }
    }
    None
}

/// Validates a Hyprland instance signature before joining it into a socket path.
#[cfg(any(target_os = "linux", test))]
fn valid_hyprland_signature(signature: &str) -> bool {
    !signature.is_empty()
        && signature.len() <= 128
        && !signature.contains('/')
        && !signature.contains('\\')
        && !signature.contains('\0')
        && signature != "."
        && signature != ".."
        && !signature.contains("..")
}

/// Queries a Hyprland IPC socket (`j/getoption animations:enabled`) with strict
/// socket checks, 80 ms I/O timeouts, and a 4 KiB read cap.
#[cfg(target_os = "linux")]
fn query_hyprland_animations_at(socket_path: &std::path::Path) -> Option<bool> {
    use std::io::{Read as _, Write as _};
    use std::os::unix::fs::FileTypeExt as _;
    use std::os::unix::net::UnixStream;

    let meta = std::fs::symlink_metadata(socket_path).ok()?;
    if !meta.file_type().is_socket() {
        return None;
    }
    let mut stream = UnixStream::connect(socket_path).ok()?;
    let timeout = std::time::Duration::from_millis(80);
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    stream.write_all(b"j/getoption animations:enabled").ok()?;
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let mut buf = Vec::new();
    let mut limited = stream.take(4097);
    limited.read_to_end(&mut buf).ok()?;
    if buf.len() > 4096 {
        return None;
    }
    parse_hyprland_animations_json(&buf)
}

#[cfg(target_os = "linux")]
fn probe_hyprland_animations() -> Option<bool> {
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    if !valid_hyprland_signature(&sig) {
        return None;
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())?;
    let socket = runtime.join("hypr").join(sig).join(".socket.sock");
    query_hyprland_animations_at(&socket)
}

#[cfg(target_os = "linux")]
fn probe_kde_kcmfonts_scale() -> Option<f64> {
    use rustix::fs::{Mode, OFlags, open};
    use std::io::Read as _;
    let config_dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|home| home.join(".config"))
        })?;
    let path = config_dir.join("kcmfonts");
    let fd = open(
        &path,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .ok()?;
    let file = std::fs::File::from(fd);
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut buf = String::new();
    file.take(64 * 1024).read_to_string(&mut buf).ok()?;
    parse_kcmfonts_scale(&buf)
}

/// GNOME's `font-rendering` "automatic" delegates the choice to the toolkit;
/// GTK 4 then renders grayscale regardless of `font-antialiasing`, so the app
/// matches its neighbours. "manual" (and desktops without the newer key)
/// follows the low-level antialiasing preference. The toolkit cannot disable
/// antialiasing, so "none" is rendered grayscale.
#[cfg(any(target_os = "linux", test))]
pub(super) fn rendering_from_gnome(
    font_rendering: Option<&str>,
    antialiasing: Option<&str>,
) -> Option<gpui_kit::TextRenderingMode> {
    use gpui_kit::TextRenderingMode::{Grayscale, Subpixel};
    if font_rendering == Some("automatic") {
        return Some(Grayscale);
    }
    match antialiasing? {
        "rgba" => Some(Subpixel),
        "grayscale" | "none" => Some(Grayscale),
        _ => None,
    }
}

/// Parses `fc-match --format '%{antialias}|%{rgba}'`. `rgba` uses fontconfig's
/// constants: 0 unknown, 1 rgb, 2 bgr, 3 vrgb, 4 vbgr, 5 none. The toolkit
/// renders horizontal stripes only and takes their order from the compositor,
/// so every other layout is rendered grayscale.
#[cfg(any(target_os = "linux", test))]
pub(super) fn rendering_from_fontconfig(defaults: &str) -> Option<gpui_kit::TextRenderingMode> {
    use gpui_kit::TextRenderingMode::{Grayscale, Subpixel};
    let mut fields = defaults.trim().split('|');
    let antialias = match fields.next()?.trim() {
        "True" | "true" | "1" => true,
        "False" | "false" | "0" => false,
        _ => return None,
    };
    let rgba: u8 = fields.next()?.trim().parse().ok()?;
    if fields.next().is_some() {
        return None;
    }
    Some(match (antialias, rgba) {
        (true, 1 | 2) => Subpixel,
        (true, 0 | 3 | 4 | 5) | (false, 0..=5) => Grayscale,
        _ => return None,
    })
}

#[cfg(target_os = "linux")]
mod portal {
    use super::{DesktopText, Observed};
    use ashpd::{desktop::settings::Settings, zbus, zvariant::Value};
    use futures::channel::mpsc::{self, Receiver, Sender};
    use futures::{FutureExt as _, StreamExt as _};
    use gpui_kit::BackgroundExecutor;
    use std::io::Read as _;
    use std::process::{Child, ChildStdout, Command, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    const INTERFACE: &str = "org.gnome.desktop.interface";
    const FONT_RENDERING: &str = "font-rendering";
    const FONT_ANTIALIASING: &str = "font-antialiasing";
    const TEXT_SCALING_FACTOR: &str = "text-scaling-factor";
    const ENABLE_ANIMATIONS: &str = "enable-animations";
    const APPEARANCE: &str = "org.freedesktop.appearance";
    const A11Y_INTERFACE: &str = "org.gnome.desktop.a11y.interface";
    /// In both the appearance and the GNOME a11y namespace.
    const REDUCED_MOTION: &str = "reduced-motion";
    const CONTRAST: &str = "contrast";
    const HIGH_CONTRAST: &str = "high-contrast";

    /// The keys a signal set, one bit each.
    type Keys = u16;
    const SET_FONT_RENDERING: Keys = 1;
    const SET_FONT_ANTIALIASING: Keys = 1 << 1;
    const SET_TEXT_SCALE: Keys = 1 << 2;
    const SET_REDUCED_MOTION: Keys = 1 << 3;
    const SET_CONTRAST: Keys = 1 << 4;
    const SET_GNOME_REDUCED_MOTION: Keys = 1 << 5;
    const SET_HIGH_CONTRAST: Keys = 1 << 6;
    const SET_ENABLE_ANIMATIONS: Keys = 1 << 7;
    /// The text keys. Only a change to one of them can need fontconfig's
    /// rendering defaults; motion and contrast keys never run `fc-match`.
    const TEXT_KEYS: Keys = SET_FONT_RENDERING | SET_FONT_ANTIALIASING | SET_TEXT_SCALE;

    const PORTAL_WAIT: Duration = Duration::from_millis(250);
    const FONTCONFIG_WAIT: Duration = Duration::from_millis(100);
    const FONTCONFIG_BYTES: usize = 128;
    /// The bound on the code font query, which Settings shows as pending
    /// meanwhile. Without a fontconfig cache, `fc-match` scans every font
    /// directory before it answers. In the September 29 cold-launch record
    /// (`docs/benchmarks/2026-09-29-code-font-cold-launch.md`) that scan
    /// outlived the earlier 500 ms bound in all 24 launches. It took about
    /// 0.8 s in all: a killed call keeps the directories it finished, and the
    /// next call needed 213 to 331 ms more. The first launch of each run
    /// needed more than two 500 ms calls. Four seconds is about five times
    /// the quiet scan, room for a slow disk or a loaded host, and still short
    /// enough that a fontconfig that never answers is reported within a few
    /// seconds.
    pub(crate) const FAMILY_WAIT: Duration = Duration::from_secs(4);
    const FAMILY_BYTES: usize = 1024;
    /// How often a running query's pipe is read, on the executor's timer.
    pub(crate) const READ_POLL: Duration = Duration::from_millis(2);
    const SIGNAL_BATCH: usize = 32;
    const CHANGE_COALESCE_WAIT: Duration = Duration::from_millis(16);

    pub(super) type Latest = Arc<Mutex<Option<DesktopText>>>;
    pub(super) struct Snapshots {
        latest: Latest,
        wake: Sender<()>,
    }

    pub(super) fn snapshots() -> (Snapshots, Receiver<()>, Latest) {
        // A futures sender has one reserved slot even with zero buffer slots.
        // Store the value separately so bursts replace, rather than queue, it.
        let (wake, receiver) = mpsc::channel(0);
        let latest = Arc::new(Mutex::new(None));
        (
            Snapshots {
                latest: latest.clone(),
                wake,
            },
            receiver,
            latest,
        )
    }

    impl Snapshots {
        fn send(&mut self, snapshot: DesktopText) -> bool {
            *self.latest.lock().unwrap_or_else(|e| e.into_inner()) = Some(snapshot);
            match self.wake.try_send(()) {
                Ok(()) => true,
                Err(error) => error.is_full(),
            }
        }
    }

    async fn bounded<T>(
        executor: &BackgroundExecutor,
        future: impl Future<Output = T>,
    ) -> Option<T> {
        match futures::future::select(Box::pin(future), executor.timer(PORTAL_WAIT)).await {
            futures::future::Either::Left((value, _)) => Some(value),
            // The losing future is dropped here, not detached behind a UI timeout.
            futures::future::Either::Right(_) => None,
        }
    }

    /// fontconfig's queries, run on this worker one `fc-match` at a time:
    /// the rendering defaults, and the desktop code font while Settings asks
    /// for it. The worker owns the one value and awaits each query, so a
    /// refresh requested while one runs waits for it and never starts a
    /// second process.
    pub(super) struct Fontconfig {
        /// `fc-match`, or a test's stand-in, without arguments.
        program: Box<dyn Fn() -> Command + Send>,
        generation: Arc<AtomicU64>,
        text: Arc<gpui_kit::TextSystem>,
    }

    impl Fontconfig {
        pub(super) fn new(generation: Arc<AtomicU64>, cx: &gpui_kit::App) -> Self {
            Self::with_program(
                Box::new(|| Command::new("fc-match")),
                generation,
                cx.text_system().clone(),
            )
        }

        pub(super) fn with_program(
            program: Box<dyn Fn() -> Command + Send>,
            generation: Arc<AtomicU64>,
            text: Arc<gpui_kit::TextSystem>,
        ) -> Self {
            Self {
                program,
                generation,
                text,
            }
        }

        /// fontconfig's `antialias|rgba` defaults for `sans-serif`.
        async fn defaults(&mut self, executor: &BackgroundExecutor) -> Option<String> {
            let mut command = (self.program)();
            command.args(["--format", "%{antialias}|%{rgba}", "sans-serif"]);
            command_output(
                executor,
                &mut command,
                FONTCONFIG_WAIT,
                FONTCONFIG_BYTES,
                || true,
            )
            .await
        }

        /// The desktop code font and the generation it answers, or `None`
        /// while the setting is off. Once a launch, on focus return and when
        /// the setting turns on, never per portal signal. A query whose
        /// setting turns off, or off and on, is stopped and answers nothing;
        /// the new generation's refresh asks again.
        pub(super) async fn code_font(
            &mut self,
            executor: &BackgroundExecutor,
        ) -> Option<(u64, Result<gpui_kit::SharedString, String>)> {
            let generation = self.generation.load(Ordering::Acquire);
            if generation == 0 {
                return None;
            }
            let current = || self.generation.load(Ordering::Acquire) == generation;
            let mut command = (self.program)();
            command.args(["--format", "%{family}", "monospace"]);
            let output =
                command_output(executor, &mut command, FAMILY_WAIT, FAMILY_BYTES, current).await;
            if !current() {
                return None;
            }
            let found = match output {
                Some(output) => {
                    let families = super::monospace_families(&output);
                    let initial = super::desktop_code_font(&self.text, &families);
                    if initial.is_err() && !families.is_empty() {
                        let loaded = self.text.all_font_names();
                        let none_loaded = families
                            .iter()
                            .all(|family| !loaded.iter().any(|name| name == family));
                        if none_loaded {
                            let commands = self.missing_face_commands(&families[0]);
                            let text_system = Arc::clone(&self.text);
                            Self::load_missing_faces_with(commands, text_system, executor, current)
                                .await;
                            if !current() {
                                return None;
                            }
                            super::desktop_code_font(&self.text, &families)
                        } else {
                            initial
                        }
                    } else {
                        initial
                    }
                }
                None => Err("fontconfig did not answer.".into()),
            };
            Some((generation, found))
        }

        fn missing_face_commands(&self, family: &str) -> Vec<Command> {
            let trimmed = family.trim();
            if trimmed.is_empty()
                || trimmed.starts_with('-')
                || trimmed
                    .chars()
                    .any(|ch| ch.is_control() || matches!(ch, ':' | '\\' | ','))
            {
                return Vec::new();
            }
            [
                trimmed.to_owned(),
                format!("{trimmed}:bold"),
                format!("{trimmed}:italic"),
                format!("{trimmed}:bold:italic"),
            ]
            .into_iter()
            .map(|pattern| {
                let mut command = (self.program)();
                command.args(["--format", "%{file}", "--", &pattern]);
                command
            })
            .collect()
        }

        /// Dynamically loads newly installed font faces (for example after
        /// `omarchy font set` updates `$XDG_CONFIG_HOME/fontconfig`) into the
        /// live `TextSystem` without requiring an app relaunch.
        ///
        /// Bounded to at most 8 distinct regular files of at most 16 MiB each,
        /// opened non-blocking and deduplicated by `(dev, ino)`.
        async fn load_missing_faces_with(
            commands: Vec<Command>,
            text_system: Arc<gpui_kit::TextSystem>,
            executor: &BackgroundExecutor,
            current: impl Fn() -> bool,
        ) {
            use std::borrow::Cow;
            use std::collections::HashSet;
            use std::io::Read as _;
            use std::os::unix::fs::MetadataExt as _;

            const MAX_FONT_FILE_BYTES: u64 = 16 * 1024 * 1024;
            const MAX_FONT_FACES: usize = 8;
            const FILE_PATH_BYTES: usize = 4096;

            let mut seen_inodes: HashSet<(u64, u64)> = HashSet::new();
            let mut faces: Vec<Cow<'static, [u8]>> = Vec::new();
            for mut command in commands {
                if !current() || faces.len() >= MAX_FONT_FACES {
                    break;
                }
                let Some(path_str) = command_output(
                    executor,
                    &mut command,
                    FAMILY_WAIT,
                    FILE_PATH_BYTES,
                    &current,
                )
                .await
                else {
                    continue;
                };
                let trimmed = path_str.trim();
                if trimmed.is_empty() || trimmed.contains('\0') {
                    continue;
                }
                let path = std::path::PathBuf::from(trimmed);
                if !path.is_absolute() {
                    continue;
                }
                let Ok(fd) = rustix::fs::open(
                    &path,
                    rustix::fs::OFlags::RDONLY
                        | rustix::fs::OFlags::NONBLOCK
                        | rustix::fs::OFlags::CLOEXEC,
                    rustix::fs::Mode::empty(),
                ) else {
                    continue;
                };
                let file = std::fs::File::from(fd);
                let Ok(meta) = file.metadata() else {
                    continue;
                };
                if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_FONT_FILE_BYTES {
                    continue;
                }
                if !seen_inodes.insert((meta.dev(), meta.ino())) {
                    continue;
                }
                let mut bytes = Vec::new();
                if file
                    .take(MAX_FONT_FILE_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .is_ok()
                    && !bytes.is_empty()
                    && (bytes.len() as u64) <= MAX_FONT_FILE_BYTES
                {
                    faces.push(Cow::Owned(bytes));
                }
            }
            if !faces.is_empty() && current() {
                let _ = text_system.add_fonts(faces);
            }
        }
    }

    struct Session {
        // Retain the private connection only for this subscription's lifetime;
        // tests supply a session without one.
        _settings: Option<Settings>,
        changes: futures::stream::BoxStream<'static, zbus::Message>,
        observed: Observed,
    }

    async fn connect() -> Option<Session> {
        let connection = zbus::connection::Builder::session()
            .ok()?
            .max_queued(SIGNAL_BATCH)
            .build()
            .await
            .ok()?;
        let settings = Settings::with_connection(connection).await.ok()?;
        // Subscribe first, on one ordered stream of every namespace, which
        // `change` selects from. Separate per-key or per-namespace streams can
        // reorder coupled font-rendering/antialiasing changes.
        let mut changes = settings
            .receive_signal("SettingChanged")
            .await
            .ok()?
            .boxed();
        let observed = snapshot(&mut changes, async {
            // A key the backend lacks answers an error, and reads as absent.
            let (
                font_rendering,
                antialiasing,
                text_scale,
                enable_animations,
                reduced_motion,
                contrast,
                gnome_reduced_motion,
                high_contrast,
            ) = futures::join!(
                settings.read(INTERFACE, FONT_RENDERING),
                settings.read(INTERFACE, FONT_ANTIALIASING),
                settings.read(INTERFACE, TEXT_SCALING_FACTOR),
                settings.read(INTERFACE, ENABLE_ANIMATIONS),
                settings.read(APPEARANCE, REDUCED_MOTION),
                settings.read(APPEARANCE, CONTRAST),
                settings.read(A11Y_INTERFACE, REDUCED_MOTION),
                settings.read(A11Y_INTERFACE, HIGH_CONTRAST),
            );
            Observed {
                font_rendering: font_rendering.ok(),
                antialiasing: antialiasing.ok(),
                text_scale: text_scale.ok(),
                fontconfig: None,
                reduced_motion: reduced_motion.ok(),
                contrast: contrast.ok(),
                gnome_reduced_motion: gnome_reduced_motion.ok(),
                high_contrast: high_contrast.ok(),
                enable_animations: enable_animations.ok(),
                hyprland_animations: None,
                kde_text_scale: None,
            }
        })
        .await;
        Some(Session {
            _settings: Some(settings),
            changes,
            observed,
        })
    }

    async fn snapshot(
        changes: &mut (impl futures::Stream<Item = zbus::Message> + Unpin),
        reads: impl Future<Output = Observed>,
    ) -> Observed {
        let reads = reads.fuse();
        futures::pin_mut!(reads);
        let mut updates = Observed::default();
        let mut seen = 0;
        let mut count = 0;
        let mut initial = loop {
            futures::select_biased! {
                initial = reads => break initial,
                message = changes.next().fuse() => match message {
                    Some(message) => {
                        seen |= change(&mut updates, message);
                        count += 1;
                        if count == SIGNAL_BATCH {
                            // Let the enclosing deadline/cancellation run even
                            // when the backend produces a never-idle stream.
                            yield_once().await;
                            count = 0;
                        }
                    },
                    None => break reads.await,
                },
            }
        };
        // Consume signals while the reads are in flight, so a full bounded
        // signal queue cannot block delivery of the read replies. A signal
        // received during the snapshot wins over that key's earlier read.
        fn take<T>(seen: Keys, key: Keys, read: &mut T, signalled: T) {
            if seen & key != 0 {
                *read = signalled;
            }
        }
        let Observed {
            font_rendering,
            antialiasing,
            text_scale,
            fontconfig: _,
            reduced_motion,
            contrast,
            gnome_reduced_motion,
            high_contrast,
            enable_animations,
            hyprland_animations: _,
            kde_text_scale: _,
        } = updates;
        take(
            seen,
            SET_FONT_RENDERING,
            &mut initial.font_rendering,
            font_rendering,
        );
        take(
            seen,
            SET_FONT_ANTIALIASING,
            &mut initial.antialiasing,
            antialiasing,
        );
        take(seen, SET_TEXT_SCALE, &mut initial.text_scale, text_scale);
        take(
            seen,
            SET_REDUCED_MOTION,
            &mut initial.reduced_motion,
            reduced_motion,
        );
        take(seen, SET_CONTRAST, &mut initial.contrast, contrast);
        take(
            seen,
            SET_GNOME_REDUCED_MOTION,
            &mut initial.gnome_reduced_motion,
            gnome_reduced_motion,
        );
        take(
            seen,
            SET_HIGH_CONTRAST,
            &mut initial.high_contrast,
            high_contrast,
        );
        take(
            seen,
            SET_ENABLE_ANIMATIONS,
            &mut initial.enable_animations,
            enable_animations,
        );
        initial
    }

    /// Applies one `SettingChanged` signal and returns the key it set, or
    /// nothing for another namespace's key, an unknown key or a malformed
    /// signal. The stream carries every namespace, so each key is matched
    /// with its own; the value is read borrowed from the message, so a
    /// signal this ignores copies nothing.
    fn change(observed: &mut Observed, message: zbus::Message) -> Keys {
        let body = message.body();
        let Ok((namespace, key, value)) = body.deserialize::<(&str, &str, Value<'_>)>() else {
            return 0;
        };
        let text = |value: &Value<'_>| <&str>::try_from(value).ok().map(str::to_owned);
        // Invalid values clear the old preference so resolution can fall back.
        match (namespace, key) {
            (INTERFACE, FONT_RENDERING) => {
                observed.font_rendering = text(&value);
                SET_FONT_RENDERING
            }
            (INTERFACE, FONT_ANTIALIASING) => {
                observed.antialiasing = text(&value);
                SET_FONT_ANTIALIASING
            }
            (INTERFACE, TEXT_SCALING_FACTOR) => {
                observed.text_scale = f64::try_from(&value).ok();
                SET_TEXT_SCALE
            }
            (INTERFACE, ENABLE_ANIMATIONS) => {
                observed.enable_animations = bool::try_from(&value).ok();
                SET_ENABLE_ANIMATIONS
            }
            (APPEARANCE, REDUCED_MOTION) => {
                observed.reduced_motion = u32::try_from(&value).ok();
                SET_REDUCED_MOTION
            }
            (APPEARANCE, CONTRAST) => {
                observed.contrast = u32::try_from(&value).ok();
                SET_CONTRAST
            }
            (A11Y_INTERFACE, REDUCED_MOTION) => {
                observed.gnome_reduced_motion = text(&value);
                SET_GNOME_REDUCED_MOTION
            }
            (A11Y_INTERFACE, HIGH_CONTRAST) => {
                observed.high_contrast = bool::try_from(&value).ok();
                SET_HIGH_CONTRAST
            }
            _ => 0,
        }
    }

    async fn yield_once() {
        let mut yielded = false;
        futures::future::poll_fn(move |cx| {
            if yielded {
                std::task::Poll::Ready(())
            } else {
                yielded = true;
                cx.waker().wake_by_ref();
                std::task::Poll::Pending
            }
        })
        .await;
    }

    /// Applies the signals already queued and returns the keys they set.
    fn drain(session: &mut Session) -> Keys {
        let mut changed = 0;
        // Fixed work per turn, even if a backend continuously emits signals.
        for _ in 0..SIGNAL_BATCH {
            match session.changes.next().now_or_never() {
                Some(Some(message)) => {
                    changed |= change(&mut session.observed, message);
                }
                _ => break,
            }
        }
        changed
    }

    /// All external reads run in one app-owned background task. Both setup
    /// and child execution have deadlines; the UI retains one latest value.
    pub(super) async fn observe(
        scales_text: bool,
        fontconfig: Fontconfig,
        sender: Snapshots,
        refresh: Receiver<()>,
        executor: BackgroundExecutor,
    ) {
        observe_with_probes(
            connect,
            super::probe_hyprland_animations,
            super::probe_kde_kcmfonts_scale,
            scales_text,
            fontconfig,
            sender,
            refresh,
            executor,
        )
        .await
    }

    /// [`observe`] with its portal connection supplied, so tests can run the
    /// loop without a session bus or host Hyprland/KDE probes.
    #[cfg(test)]
    async fn observe_with<C: Future<Output = Option<Session>>>(
        connect: impl Fn() -> C,
        scales_text: bool,
        fontconfig: Fontconfig,
        sender: Snapshots,
        refresh: Receiver<()>,
        executor: BackgroundExecutor,
    ) {
        observe_with_probes(
            connect,
            || None,
            || None,
            scales_text,
            fontconfig,
            sender,
            refresh,
            executor,
        )
        .await
    }

    #[expect(clippy::too_many_arguments)]
    async fn observe_with_probes<C: Future<Output = Option<Session>>>(
        connect: impl Fn() -> C,
        hyprland_probe: impl Fn() -> Option<bool>,
        kde_scale_probe: impl Fn() -> Option<f64>,
        scales_text: bool,
        mut fontconfig: Fontconfig,
        mut sender: Snapshots,
        mut refresh: Receiver<()>,
        executor: BackgroundExecutor,
    ) {
        // The portal's last answer, once a session has given one.
        let mut known: Option<Observed> = None;
        loop {
            let mut session = bounded(&executor, connect()).await.flatten();
            if let Some(session) = &mut session {
                drain(session);
            }
            // A refresh whose connection fails or outlives its bound keeps
            // the last answer and sends nothing, so the desktop's preferences
            // hold until a refresh connects again. A desktop that never
            // answered resolves without portal values at every attempt.
            let keeps = session.is_none() && known.is_some();
            let mut observed = match &session {
                Some(session) => session.observed.clone(),
                None => known.clone().unwrap_or_default(),
            };
            if observed.reduced_motion.is_none() {
                observed.hyprland_animations = hyprland_probe();
            }
            if scales_text && observed.text_scale.is_none() {
                observed.kde_text_scale = kde_scale_probe();
            }
            if !keeps {
                if super::rendering_from_gnome(
                    observed.font_rendering.as_deref(),
                    observed.antialiasing.as_deref(),
                )
                .is_none()
                {
                    observed.fontconfig = fontconfig.defaults(&executor).await;
                }
                // Launch waits for the first snapshot, so the code font
                // lookup follows it rather than holding the window back. The
                // lookup holds this loop, so a refresh requested meanwhile
                // waits for it.
                if !sender.send(observed.resolve(scales_text)) {
                    return;
                }
            }
            let code = fontconfig.code_font(&executor).await;
            let resolve = |observed: &Observed| DesktopText {
                code_font: code.clone(),
                ..observed.resolve(scales_text)
            };
            if code.is_some() && !sender.send(resolve(&observed)) {
                return;
            }
            let Some(mut session) = session else {
                if refresh.next().await.is_none() {
                    return;
                }
                continue;
            };
            session.observed = observed;
            loop {
                // Focus requests and changes are bounded independently. Refresh
                // replaces the connection, including a lost/restarted portal.
                let message = futures::select_biased! {
                    request = refresh.next().fuse() => {
                        if request.is_none() { return; }
                        break;
                    },
                    message = session.changes.next().fuse() => message,
                };
                let Some(message) = message else {
                    if refresh.next().await.is_none() {
                        return;
                    }
                    break;
                };
                let changed = change(&mut session.observed, message) | drain(&mut session);
                if changed != 0 {
                    // fontconfig's defaults stand in for unresolved GNOME
                    // rendering keys, so only a text key's change asks again.
                    if changed & TEXT_KEYS != 0
                        && super::rendering_from_gnome(
                            session.observed.font_rendering.as_deref(),
                            session.observed.antialiasing.as_deref(),
                        )
                        .is_none()
                    {
                        session.observed.fontconfig = fontconfig.defaults(&executor).await;
                    }
                    if !sender.send(resolve(&session.observed)) {
                        return;
                    }
                }
                executor.timer(CHANGE_COALESCE_WAIT).await;
            }
            known = Some(session.observed);
        }
    }

    struct ChildGuard(Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            // Reap even on an output-limit/read error or deadline. No detached
            // subprocess or reader thread survives a failed query.
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Runs `command` without blocking a worker thread: its pipe is read
    /// every [`READ_POLL`] on the executor's timer, at most `limit` bytes are
    /// accepted, and the child is killed and reaped when it fails, outlives
    /// `timeout`, `keep` turns false or the query is dropped. It is always
    /// reaped before this returns.
    async fn command_output(
        executor: &BackgroundExecutor,
        command: &mut Command,
        timeout: Duration,
        limit: usize,
        keep: impl Fn() -> bool,
    ) -> Option<String> {
        let mut child = ChildGuard(
            command
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .stdout(Stdio::piped())
                .spawn()
                .ok()?,
        );
        let mut stdout = child.0.stdout.take()?;
        let nonblocking_ok = rustix::fs::fcntl_getfl(&stdout)
            .and_then(|flags| {
                rustix::fs::fcntl_setfl(&stdout, flags | rustix::fs::OFlags::NONBLOCK)
            })
            .is_ok();
        if !nonblocking_ok {
            return None;
        }
        let read = async {
            let mut output = Vec::with_capacity(limit);
            let mut buffer = vec![0; limit + 1];
            loop {
                if let Some(result) =
                    read_available(&mut child.0, &mut stdout, &mut output, &mut buffer, limit)
                {
                    return result;
                }
                if !keep() {
                    return None;
                }
                executor.timer(READ_POLL).await;
            }
        };
        match futures::future::select(Box::pin(read), executor.timer(timeout)).await {
            futures::future::Either::Left((output, _)) => output,
            futures::future::Either::Right(_) => None,
        }
        // `child` drops here: killed if still running, and reaped.
    }

    /// One read of everything the pipe holds: `None` while the child may
    /// write more, otherwise the query's result. A child that had exited
    /// before the read has its whole answer in the pipe, so the query ends
    /// once the read drains it, whether or not the pipe has closed: a
    /// process another thread spawns while this child starts holds a copy
    /// of the pipe's write end until that process execs, which a loaded host
    /// can delay well past this child's exit.
    fn read_available(
        child: &mut Child,
        stdout: &mut ChildStdout,
        output: &mut Vec<u8>,
        buffer: &mut [u8],
        limit: usize,
    ) -> Option<Option<String>> {
        let Ok(exited) = child.try_wait() else {
            return Some(None);
        };
        loop {
            match stdout.read(buffer) {
                Ok(0) => break,
                Ok(count) => {
                    if output.len() + count > limit {
                        return Some(None);
                    }
                    output.extend_from_slice(&buffer[..count]);
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => match exited {
                    Some(_) => break,
                    // A running child may write more.
                    None => return None,
                },
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => return Some(None),
            }
        }
        // Drained: the child had exited, or it closed the pipe and may still
        // be exiting.
        let status = match exited {
            Some(status) => status,
            None => match child.try_wait() {
                Ok(Some(status)) => status,
                Ok(None) => return None,
                Err(_) => return Some(None),
            },
        };
        Some(
            status
                .success()
                .then(|| String::from_utf8(std::mem::take(output)).ok())
                .flatten(),
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use ashpd::zvariant::OwnedValue;

        fn signal(namespace: &str, key: &str, value: OwnedValue) -> zbus::Message {
            zbus::Message::signal(
                "/org/freedesktop/portal/desktop",
                "org.freedesktop.portal.Settings",
                "SettingChanged",
            )
            .unwrap()
            .build(&(namespace, key, value))
            .unwrap()
        }

        fn text(value: &str) -> OwnedValue {
            OwnedValue::from(ashpd::zvariant::Str::from(value))
        }

        #[test]
        fn snapshot_drains_bursts_during_reads_and_keeps_latest_signals() {
            use futures::SinkExt as _;
            let (mut sender, mut changes) = mpsc::channel(0);
            let (reply, reads) = futures::channel::oneshot::channel();
            let emit = async move {
                for index in 0..100 {
                    sender
                        .send(signal(
                            INTERFACE,
                            TEXT_SCALING_FACTOR,
                            OwnedValue::from(index as f64),
                        ))
                        .await
                        .unwrap();
                }
                // Wrong type must clear the previous antialiasing value.
                sender
                    .send(signal(
                        INTERFACE,
                        FONT_ANTIALIASING,
                        OwnedValue::from(123u32),
                    ))
                    .await
                    .unwrap();
                reply
                    .send(Observed {
                        font_rendering: Some("manual".into()),
                        antialiasing: Some("rgba".into()),
                        text_scale: Some(1.25),
                        ..Observed::default()
                    })
                    .unwrap();
            };
            let (observed, ()) = futures::executor::block_on(async {
                futures::join!(snapshot(&mut changes, async { reads.await.unwrap() }), emit)
            });
            assert_eq!(observed.font_rendering.as_deref(), Some("manual"));
            assert_eq!(observed.antialiasing, None);
            assert_eq!(observed.text_scale, Some(99.0));
        }

        /// The one stream carries every namespace: each motion and contrast
        /// key is read in its own namespace, the same name in another
        /// namespace and unknown keys change nothing, and a value of the
        /// wrong type clears the key's old value.
        #[test]
        fn change_reads_each_motion_and_contrast_key_in_its_own_namespace() {
            let mut observed = Observed::default();
            for (namespace, key, value, set) in [
                (
                    APPEARANCE,
                    REDUCED_MOTION,
                    OwnedValue::from(1u32),
                    SET_REDUCED_MOTION,
                ),
                (APPEARANCE, CONTRAST, OwnedValue::from(1u32), SET_CONTRAST),
                (
                    A11Y_INTERFACE,
                    REDUCED_MOTION,
                    text("reduce"),
                    SET_GNOME_REDUCED_MOTION,
                ),
                (
                    A11Y_INTERFACE,
                    HIGH_CONTRAST,
                    OwnedValue::from(true),
                    SET_HIGH_CONTRAST,
                ),
                (
                    INTERFACE,
                    ENABLE_ANIMATIONS,
                    OwnedValue::from(false),
                    SET_ENABLE_ANIMATIONS,
                ),
            ] {
                assert_eq!(
                    change(&mut observed, signal(namespace, key, value)),
                    set,
                    "{namespace} {key}"
                );
            }
            let read = Observed {
                reduced_motion: Some(1),
                contrast: Some(1),
                gnome_reduced_motion: Some("reduce".into()),
                high_contrast: Some(true),
                enable_animations: Some(false),
                ..Observed::default()
            };
            assert_eq!(observed, read);

            for (namespace, key, value) in [
                (INTERFACE, REDUCED_MOTION, OwnedValue::from(0u32)),
                (INTERFACE, CONTRAST, OwnedValue::from(0u32)),
                (INTERFACE, HIGH_CONTRAST, OwnedValue::from(false)),
                (A11Y_INTERFACE, CONTRAST, OwnedValue::from(0u32)),
                (A11Y_INTERFACE, ENABLE_ANIMATIONS, OwnedValue::from(true)),
                (A11Y_INTERFACE, FONT_ANTIALIASING, text("rgba")),
                (APPEARANCE, HIGH_CONTRAST, OwnedValue::from(false)),
                (APPEARANCE, ENABLE_ANIMATIONS, OwnedValue::from(true)),
                (APPEARANCE, TEXT_SCALING_FACTOR, OwnedValue::from(2.0)),
                (
                    "org.gnome.desktop.a11y",
                    REDUCED_MOTION,
                    text("no-preference"),
                ),
                (APPEARANCE, "color-scheme", OwnedValue::from(1u32)),
                (A11Y_INTERFACE, "show-status-shapes", OwnedValue::from(true)),
                (INTERFACE, "gtk-theme", text("Adwaita")),
            ] {
                assert_eq!(
                    change(&mut observed, signal(namespace, key, value)),
                    0,
                    "{namespace} {key}"
                );
            }
            assert_eq!(observed, read);

            for (namespace, key, value, set) in [
                (APPEARANCE, REDUCED_MOTION, text("1"), SET_REDUCED_MOTION),
                (APPEARANCE, CONTRAST, OwnedValue::from(true), SET_CONTRAST),
                (
                    A11Y_INTERFACE,
                    REDUCED_MOTION,
                    OwnedValue::from(1u32),
                    SET_GNOME_REDUCED_MOTION,
                ),
                (
                    A11Y_INTERFACE,
                    HIGH_CONTRAST,
                    text("true"),
                    SET_HIGH_CONTRAST,
                ),
                (
                    INTERFACE,
                    ENABLE_ANIMATIONS,
                    OwnedValue::from(0u32),
                    SET_ENABLE_ANIMATIONS,
                ),
            ] {
                assert_eq!(
                    change(&mut observed, signal(namespace, key, value)),
                    set,
                    "{namespace} {key}"
                );
            }
            assert_eq!(observed, Observed::default());
        }

        /// A motion or contrast signal received during the initial reads wins
        /// over that key's read, a wrong type clearing it, while a key no
        /// signal named keeps its read.
        #[test]
        fn a_motion_or_contrast_signal_during_the_reads_wins_over_its_read() {
            use futures::SinkExt as _;
            let (mut sender, mut changes) = mpsc::channel(0);
            let (reply, reads) = futures::channel::oneshot::channel();
            let emit = async move {
                for (namespace, key, value) in [
                    (APPEARANCE, REDUCED_MOTION, OwnedValue::from(1u32)),
                    (APPEARANCE, CONTRAST, OwnedValue::from(1u32)),
                    (A11Y_INTERFACE, REDUCED_MOTION, text("reduce")),
                    (A11Y_INTERFACE, HIGH_CONTRAST, text("yes")),
                    (INTERFACE, ENABLE_ANIMATIONS, OwnedValue::from(false)),
                ] {
                    sender.send(signal(namespace, key, value)).await.unwrap();
                }
                reply
                    .send(Observed {
                        font_rendering: Some("automatic".into()),
                        reduced_motion: Some(0),
                        contrast: Some(0),
                        gnome_reduced_motion: Some("no-preference".into()),
                        high_contrast: Some(true),
                        enable_animations: Some(true),
                        ..Observed::default()
                    })
                    .unwrap();
            };
            let (observed, ()) = futures::executor::block_on(async {
                futures::join!(snapshot(&mut changes, async { reads.await.unwrap() }), emit)
            });
            assert_eq!(
                observed,
                Observed {
                    font_rendering: Some("automatic".into()),
                    reduced_motion: Some(1),
                    contrast: Some(1),
                    gnome_reduced_motion: Some("reduce".into()),
                    high_contrast: None,
                    enable_animations: Some(false),
                    ..Observed::default()
                }
            );
        }

        #[gpui_kit::test]
        async fn portal_deadline_drops_pending_work(cx: &mut gpui_kit::TestAppContext) {
            use std::sync::atomic::{AtomicBool, Ordering};
            struct Pending(Arc<AtomicBool>);
            impl Drop for Pending {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::SeqCst);
                }
            }
            let dropped = Arc::new(AtomicBool::new(false));
            let pending = Pending(dropped.clone());
            let executor = cx.executor();
            let task = executor.clone().spawn(async move {
                bounded(&executor, async move {
                    let _pending = pending;
                    futures::future::pending::<()>().await;
                })
                .await
            });
            cx.run_until_parked();
            cx.executor().advance_clock(PORTAL_WAIT);
            assert_eq!(task.await, None);
            assert!(dropped.load(Ordering::SeqCst));
        }

        #[test]
        fn continuously_ready_signals_yield_to_cancellation() {
            let message = signal(INTERFACE, TEXT_SCALING_FACTOR, OwnedValue::from(1.25));
            let mut changes = futures::stream::repeat(message);
            // A perpetually ready source must still return Pending instead of
            // monopolizing one poll and defeating the enclosing deadline.
            assert!(
                snapshot(&mut changes, futures::future::pending())
                    .now_or_never()
                    .is_none()
            );
        }

        #[test]
        fn snapshots_replace_bursts_and_detect_receiver_shutdown() {
            let (mut sender, mut receiver, latest) = snapshots();
            for index in 0..10_000 {
                assert!(sender.send(DesktopText {
                    rendering: gpui_kit::TextRenderingMode::Grayscale,
                    text_scale: index as f32,
                    code_font: None,
                    display: Default::default(),
                }));
            }
            assert_eq!(latest.lock().unwrap().take().unwrap().text_scale, 9999.0);
            assert!(matches!(receiver.next().now_or_never(), Some(Some(()))));
            assert!(receiver.next().now_or_never().is_none());
            drop(receiver);
            assert!(!sender.send(Observed::default().resolve(true)));
        }

        /// Runs `query` on the executor: real time passes alone until
        /// `ready`, then with its clock until the query ends. A child that
        /// exits before the query's first read is reaped by that read, so
        /// the query can end before `ready` could ever hold.
        fn finish<T: Send + 'static>(
            cx: &gpui_kit::TestAppContext,
            mut ready: impl FnMut() -> bool,
            query: impl Future<Output = T> + Send + 'static,
        ) -> T {
            let result = Arc::new(Mutex::new(None));
            let slot = result.clone();
            cx.executor()
                .spawn(async move { *slot.lock().unwrap() = Some(query.await) })
                .detach();
            until_clock_held(cx, || result.lock().unwrap().is_some() || ready());
            until(cx, || result.lock().unwrap().is_some());
            result.lock().unwrap().take().unwrap()
        }

        /// Waits while real time and the test clock pass together, for a
        /// real child's output to reach a query that reads it on that clock.
        #[track_caller]
        fn until(cx: &gpui_kit::TestAppContext, mut done: impl FnMut() -> bool) {
            let started = std::time::Instant::now();
            while !done() {
                assert!(started.elapsed() < Duration::from_secs(30), "timed out");
                super::super::pass_real_time(&cx.executor());
            }
        }

        /// [`until`] with the test clock held, for a stand-in to start or to
        /// answer: however slowly a loaded host runs it, the wait spends
        /// none of its query's bound, which the test then passes exactly.
        #[track_caller]
        fn until_clock_held(cx: &gpui_kit::TestAppContext, mut done: impl FnMut() -> bool) {
            let started = std::time::Instant::now();
            while !done() {
                assert!(started.elapsed() < Duration::from_secs(30), "timed out");
                super::super::pass_real_time_only(&cx.executor());
            }
        }

        fn sh(script: &str) -> Command {
            let mut command = Command::new("sh");
            command.args(["-c", script, "fixture"]);
            command
        }

        /// Each script first records its process id, and the clock is held
        /// until the script has exited, or for one that does not, until it
        /// has recorded the id: its start spends none of the bound.
        #[gpui_kit::test]
        fn fontconfig_child_output_and_lifetime_are_bounded(cx: &mut gpui_kit::TestAppContext) {
            let output = |script: &str, timeout: Duration, exits: bool| {
                let pid_file = tempfile::NamedTempFile::new().unwrap();
                let pid = || -> Option<libc::pid_t> {
                    let recorded = std::fs::read_to_string(pid_file.path()).ok()?;
                    recorded.strip_suffix('\n')?.parse().ok()
                };
                let mut command = sh(&format!("echo $$ > \"$1\"; {script}"));
                command.arg(pid_file.path());
                let executor = cx.executor();
                let output = finish(
                    cx,
                    || pid().is_some_and(|pid| !exits || super::super::exited_unreaped(pid)),
                    async move {
                        command_output(&executor, &mut command, timeout, FONTCONFIG_BYTES, || true)
                            .await
                    },
                );
                (output, pid().unwrap())
            };
            let second = Duration::from_secs(1);
            assert_eq!(
                output("printf 'True|1'", second, true).0,
                Some("True|1".into())
            );
            assert_eq!(output("printf 'True|1'; exit 1", second, true).0, None);
            assert_eq!(
                output("while :; do printf '0123456789'; done", second, false).0,
                None
            );
            // The direct child replaces its shell, so this also detects a leaked
            // sleeper without creating an unrelated descendant process.
            let started = std::time::Instant::now();
            let (sleeper, pid) = output("exec sleep 30", Duration::from_millis(40), false);
            assert_eq!(sleeper, None);
            assert!(started.elapsed() < Duration::from_secs(2));
            assert!(super::super::reaped(pid));
        }

        /// A process another thread spawns while a query's child starts holds
        /// a copy of the pipe's write end until it execs, so the pipe can stay
        /// open after the child exits. The query still ends at its first read
        /// poll after the exit, with the child's whole answer. Here the child
        /// leaves a background sleeper holding the pipe, and the clock is held
        /// until the child has exited, then passes one read poll.
        #[gpui_kit::test]
        fn a_query_ends_with_its_child_while_another_process_holds_its_pipe(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            let ids = tempfile::tempdir().unwrap();
            let pid = |name: &str| -> Option<libc::pid_t> {
                let recorded = std::fs::read_to_string(ids.path().join(name)).ok()?;
                recorded.strip_suffix('\n')?.parse().ok()
            };
            let mut command =
                sh("sleep 30 & echo $! > \"$1/holder\"; echo $$ > \"$1/child\"; printf 'True|1'");
            command.arg(ids.path());
            let result = Arc::new(Mutex::new(None));
            let slot = result.clone();
            let executor = cx.executor();
            cx.executor()
                .spawn(async move {
                    let output = command_output(
                        &executor,
                        &mut command,
                        Duration::from_secs(1),
                        FONTCONFIG_BYTES,
                        || true,
                    )
                    .await;
                    *slot.lock().unwrap() = Some(output);
                })
                .detach();
            // The query's first read reaps a child that has already exited.
            until_clock_held(cx, || {
                result.lock().unwrap().is_some()
                    || pid("child").is_some_and(super::super::exited_unreaped)
            });
            super::super::pass_real_time(&cx.executor());
            let answered = result.lock().unwrap().take();
            if let Some(holder) = pid("holder").and_then(rustix::process::Pid::from_raw) {
                let _ = rustix::process::kill_process(holder, rustix::process::Signal::KILL);
            }
            assert_eq!(answered, Some(Some("True|1".into())));
        }

        fn stand_in(generation: &Arc<AtomicU64>, fake: &super::super::StandIn) -> Fontconfig {
            Fontconfig::with_program(
                fake.program(),
                generation.clone(),
                super::super::bundled_text(),
            )
        }

        /// A cold fontconfig cache: the code font query outlives the earlier
        /// 500 ms bound while focus returns several times. No second query
        /// starts while it runs, its late answer is used, and the refreshes
        /// requested meanwhile join into one more pass after it. No query,
        /// defaults included, overlaps another, and every one is reaped.
        #[gpui_kit::test]
        fn a_late_code_font_answer_is_used_and_queries_never_overlap(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            let fake = super::super::StandIn::new();
            let generation = Arc::new(AtomicU64::new(1));
            let (sender, _wakes, latest) = snapshots();
            let (mut refresh, requests) = mpsc::channel(0);
            let executor = cx.executor();
            let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let finished = done.clone();
            let worker = observe_with(
                || async { None },
                false,
                stand_in(&generation, &fake),
                sender,
                requests,
                executor.clone(),
            );
            executor
                .spawn(async move {
                    worker.await;
                    finished.store(true, Ordering::SeqCst);
                })
                .detach();
            let mut seen = Vec::new();
            let collect = |seen: &mut Vec<DesktopText>| {
                seen.extend(latest.lock().unwrap().take());
            };

            // Real time passes alone while a query's process starts and
            // answers, and the clock one read poll once it has exited, so a
            // slow start spends none of the query's bound.
            let read_answer = |count: usize, seen: &mut Vec<DesktopText>| {
                until_clock_held(cx, || fake.exited(count));
                super::super::pass_real_time(&executor);
                collect(seen);
            };
            read_answer(1, &mut seen);
            until_clock_held(cx, || fake.code_font_queries() == 1);
            // The defaults answered, and launch's snapshot did not wait.
            assert_eq!(seen.len(), 1);
            assert_eq!(seen[0].rendering, gpui_kit::TextRenderingMode::Subpixel);
            assert_eq!(seen[0].code_font, None);

            for _ in 0..3 {
                let _ = refresh.try_send(());
            }
            executor.advance_clock(Duration::from_millis(1500));
            executor.run_until_parked();
            super::super::pass_real_time(&executor);
            collect(&mut seen);
            assert_eq!(seen.len(), 1, "the lookup is still pending at 1.5 s");
            assert_eq!(fake.code_font_queries(), 1, "a refresh waits for it");

            fake.answer("DejaVu Sans Mono");
            // The late answer, then the refreshes' one pass: its defaults and
            // its code font.
            for count in 2..=4 {
                read_answer(count, &mut seen);
            }
            // Snapshots replace one another between reads, so a query whose
            // process ended before its first read can leave only the pass's.
            let found = Some((1, Ok(gpui_kit::SharedString::from("DejaVu Sans Mono"))));
            assert_eq!(seen.last().unwrap().code_font, found);
            assert!(
                seen.iter()
                    .all(|snapshot| snapshot.code_font.is_none() || snapshot.code_font == found)
            );
            for _ in 0..50 {
                super::super::pass_real_time(&executor);
            }
            assert_eq!(fake.code_font_queries(), 2, "three refreshes, one pass");
            assert_eq!(fake.queries().len(), 4, "defaults and code font, twice");
            assert!(!fake.overlapped());

            drop(refresh);
            until(cx, || done.load(Ordering::SeqCst));
            assert!(fake.reaped());
        }

        /// A portal session without a bus: `observed` stands for its reads,
        /// and the returned sender emits its signals.
        fn fake_session(observed: Observed) -> (Session, mpsc::UnboundedSender<zbus::Message>) {
            let (signals, changes) = mpsc::unbounded();
            let session = Session {
                _settings: None,
                changes: changes.boxed(),
                observed,
            };
            (session, signals)
        }

        /// A connection whose attempts answer `sessions` in order, `None`
        /// failing to connect, and then fail.
        fn connect_to(
            sessions: Vec<Option<Session>>,
        ) -> impl Fn() -> futures::future::Ready<Option<Session>> {
            let sessions = Mutex::new(std::collections::VecDeque::from(sessions));
            move || futures::future::ready(sessions.lock().unwrap().pop_front().flatten())
        }

        /// On a desktop whose GNOME rendering keys do not decide, rendering
        /// falls back to fontconfig. A burst of motion and contrast changes
        /// sends its snapshot at once and runs no `fc-match`; a change to a
        /// text key runs one.
        #[gpui_kit::test]
        fn motion_and_contrast_changes_never_ask_fontconfig_again(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use gpui_kit::TextRenderingMode::Subpixel;
            let fake = super::super::StandIn::new();
            // The code font setting is off, so only the defaults are queried.
            let generation = Arc::new(AtomicU64::new(0));
            let (session, signals) = fake_session(Observed::default());
            let (sender, _wakes, latest) = snapshots();
            let (refresh, requests) = mpsc::channel(0);
            let executor = cx.executor();
            let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let finished = done.clone();
            let worker = observe_with(
                connect_to(vec![Some(session)]),
                false,
                stand_in(&generation, &fake),
                sender,
                requests,
                executor.clone(),
            );
            executor
                .spawn(async move {
                    worker.await;
                    finished.store(true, Ordering::SeqCst);
                })
                .detach();
            let defaults = || {
                fake.queries()
                    .iter()
                    .filter(|(_, pattern)| pattern == "sans-serif")
                    .count()
            };

            // The launch snapshot asks fontconfig, which answers subpixel.
            until_clock_held(cx, || fake.exited(1));
            super::super::pass_real_time(&executor);
            let launch = latest.lock().unwrap().take().expect("the launch snapshot");
            assert_eq!(launch.rendering, Subpixel);
            assert_eq!(defaults(), 1);

            for _ in 0..3 {
                for (namespace, key, value) in [
                    (APPEARANCE, REDUCED_MOTION, OwnedValue::from(1u32)),
                    (APPEARANCE, CONTRAST, OwnedValue::from(1u32)),
                    (A11Y_INTERFACE, REDUCED_MOTION, text("reduce")),
                    (A11Y_INTERFACE, HIGH_CONTRAST, OwnedValue::from(true)),
                    (INTERFACE, ENABLE_ANIMATIONS, OwnedValue::from(false)),
                ] {
                    signals
                        .unbounded_send(signal(namespace, key, value))
                        .unwrap();
                }
            }
            // The test clock alone: a snapshot waiting on a real `fc-match`
            // could not be sent here.
            for _ in 0..4 {
                executor.advance_clock(CHANGE_COALESCE_WAIT);
                executor.run_until_parked();
            }
            let burst = latest.lock().unwrap().take().expect("the burst's snapshot");
            assert_eq!(burst.rendering, Subpixel, "fontconfig's answer stands");
            assert!(
                burst.display.reduce_motion && burst.display.increase_contrast,
                "{:?}",
                burst.display
            );
            for _ in 0..50 {
                super::super::pass_real_time(&executor);
            }
            assert_eq!(defaults(), 1, "motion and contrast run no fc-match");

            // A text key's change that leaves the GNOME keys undecided asks
            // fontconfig once.
            signals
                .unbounded_send(signal(INTERFACE, FONT_ANTIALIASING, text("lcd-v")))
                .unwrap();
            executor.run_until_parked();
            until_clock_held(cx, || fake.exited(2));
            super::super::pass_real_time(&executor);
            let text_change = latest.lock().unwrap().take();
            assert_eq!(
                text_change.map(|snapshot| snapshot.rendering),
                Some(Subpixel)
            );
            for _ in 0..50 {
                super::super::pass_real_time(&executor);
            }
            assert_eq!(defaults(), 2, "a text key's change runs one");
            assert_eq!(fake.queries().len(), 2, "and no code font query");

            drop(refresh);
            until(cx, || done.load(Ordering::SeqCst));
            drop(signals);
            assert!(fake.reaped());
            assert!(!fake.overlapped());
        }

        /// Focus return picks up a change made while the window was
        /// inactive: the refresh it requests replaces the connection, reads
        /// again and sends a snapshot with what the desktop says now.
        #[gpui_kit::test]
        fn a_refresh_reconnects_and_sends_what_the_desktop_reads_now(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            use crate::native_accessibility::DisplayPreferences;
            let fake = super::super::StandIn::new();
            let generation = Arc::new(AtomicU64::new(0));
            // GNOME's rendering keys decide, so fontconfig is never asked.
            let decided = Observed {
                font_rendering: Some("automatic".into()),
                ..Observed::default()
            };
            let (first, _first_signals) = fake_session(decided.clone());
            let (second, _second_signals) = fake_session(Observed {
                gnome_reduced_motion: Some("reduce".into()),
                high_contrast: Some(true),
                ..decided
            });
            let (sender, _wakes, latest) = snapshots();
            let (mut refresh, requests) = mpsc::channel(0);
            let executor = cx.executor();
            let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let finished = done.clone();
            let worker = observe_with(
                connect_to(vec![Some(first), Some(second)]),
                false,
                stand_in(&generation, &fake),
                sender,
                requests,
                executor.clone(),
            );
            executor
                .spawn(async move {
                    worker.await;
                    finished.store(true, Ordering::SeqCst);
                })
                .detach();
            executor.run_until_parked();
            let launch = latest.lock().unwrap().take().expect("the launch snapshot");
            assert_eq!(launch.display, DisplayPreferences::default());

            refresh.try_send(()).unwrap();
            executor.run_until_parked();
            let returned = latest
                .lock()
                .unwrap()
                .take()
                .expect("the refresh's snapshot");
            assert_eq!(
                returned.display,
                DisplayPreferences {
                    reduce_motion: true,
                    increase_contrast: true,
                    reduce_transparency: false,
                }
            );
            assert!(fake.queries().is_empty(), "{:?}", fake.queries());

            drop(refresh);
            executor.run_until_parked();
            assert!(done.load(Ordering::SeqCst));
        }

        /// Once the portal has answered, a refresh whose connection fails
        /// keeps that answer and sends no snapshot, so the desktop's reduced
        /// motion stays on rather than resetting until the next good refresh;
        /// a later refresh that connects sends what the desktop says then.
        #[gpui_kit::test]
        fn a_failed_refresh_keeps_the_desktops_last_answer(cx: &mut gpui_kit::TestAppContext) {
            let fake = super::super::StandIn::new();
            let generation = Arc::new(AtomicU64::new(0));
            // GNOME's rendering keys decide, so fontconfig is never asked.
            let decided = Observed {
                font_rendering: Some("automatic".into()),
                ..Observed::default()
            };
            let (reducing, _reducing_signals) = fake_session(Observed {
                enable_animations: Some(false),
                ..decided.clone()
            });
            let (animating, _animating_signals) = fake_session(Observed {
                enable_animations: Some(true),
                ..decided
            });
            let (sender, _wakes, latest) = snapshots();
            let (mut refresh, requests) = mpsc::channel(0);
            let executor = cx.executor();
            let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let finished = done.clone();
            let worker = observe_with(
                connect_to(vec![Some(reducing), None, Some(animating)]),
                false,
                stand_in(&generation, &fake),
                sender,
                requests,
                executor.clone(),
            );
            executor
                .spawn(async move {
                    worker.await;
                    finished.store(true, Ordering::SeqCst);
                })
                .detach();
            // Applies the latest snapshot, as the app's update task does,
            // and says whether there was one.
            let apply_latest = |cx: &mut gpui_kit::TestAppContext| {
                executor.run_until_parked();
                let snapshot = latest.lock().unwrap_or_else(|e| e.into_inner()).take();
                let sent = snapshot.is_some();
                if let Some(snapshot) = snapshot {
                    cx.update(|cx| super::super::apply(snapshot, cx));
                }
                sent
            };
            let reduced = |cx: &mut gpui_kit::TestAppContext| cx.read(|cx| cx.reduce_motion());

            assert!(apply_latest(cx), "the launch snapshot");
            assert!(reduced(cx));

            refresh.try_send(()).unwrap();
            assert!(!apply_latest(cx), "a failed refresh sends nothing");
            assert!(reduced(cx), "and the desktop's answer holds");

            refresh.try_send(()).unwrap();
            assert!(apply_latest(cx), "a refresh that connects sends its answer");
            assert!(!reduced(cx));
            assert!(fake.queries().is_empty(), "{:?}", fake.queries());

            drop(refresh);
            cx.executor().run_until_parked();
            assert!(done.load(Ordering::SeqCst));
        }

        /// A query that outlives the bound is killed, reaped and reported
        /// unavailable, not before.
        #[gpui_kit::test]
        fn a_code_font_query_past_the_bound_is_killed_and_unavailable(
            cx: &mut gpui_kit::TestAppContext,
        ) {
            let fake = super::super::StandIn::new();
            let generation = Arc::new(AtomicU64::new(7));
            let mut fontconfig = stand_in(&generation, &fake);
            let executor = cx.executor();
            let result = Arc::new(Mutex::new(None));
            let slot = result.clone();
            let lookup = executor.clone();
            executor
                .spawn(async move {
                    *slot.lock().unwrap() = Some(fontconfig.code_font(&lookup).await);
                })
                .detach();
            until_clock_held(cx, || fake.queries().len() == 1);
            executor.advance_clock(FAMILY_WAIT - Duration::from_millis(50));
            executor.run_until_parked();
            assert!(result.lock().unwrap().is_none());
            executor.advance_clock(Duration::from_millis(50));
            executor.run_until_parked();
            assert_eq!(
                result.lock().unwrap().take(),
                Some(Some((7, Err("fontconfig did not answer.".into()))))
            );
            assert!(fake.reaped());
        }

        /// Turning the setting off, or off and on, stops a running query at
        /// once: it answers nothing, and its process is killed and reaped.
        #[gpui_kit::test]
        fn a_code_font_query_for_a_changed_setting_stops(cx: &mut gpui_kit::TestAppContext) {
            for next in [0, 2] {
                let fake = super::super::StandIn::new();
                let generation = Arc::new(AtomicU64::new(1));
                let mut fontconfig = stand_in(&generation, &fake);
                let executor = cx.executor();
                let result = Arc::new(Mutex::new(None));
                let slot = result.clone();
                let lookup = executor.clone();
                executor
                    .spawn(async move {
                        *slot.lock().unwrap() = Some(fontconfig.code_font(&lookup).await);
                    })
                    .detach();
                until_clock_held(cx, || fake.queries().len() == 1);
                generation.store(next, Ordering::Release);
                super::super::pass_real_time(&executor);
                assert_eq!(result.lock().unwrap().take(), Some(None), "{next}");
                assert!(fake.reaped());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::TextRenderingMode::{Grayscale, Subpixel};

    #[cfg(target_os = "linux")]
    #[test]
    fn bundled_code_font_is_monospace_in_every_style_without_system_fonts() {
        use gpui_kit::{FontStyle, FontWeight, PlatformTextSystem as _};
        use gpui_wgpu::CosmicTextSystem;

        // The faces register under the name the default code family names,
        // which is the one that skips the code font features.
        assert_eq!(crate::mono(), BUNDLED_CODE_FAMILY);
        let code = gpui_kit::font(BUNDLED_CODE_FAMILY);
        // What a session without the installed family saw before the bundle.
        let bare = CosmicTextSystem::new_without_system_fonts("IBM Plex Sans");
        assert!(bare.font_id(&code).is_err());

        let text = CosmicTextSystem::new_without_system_fonts("IBM Plex Sans");
        text.add_fonts(code_font_faces()).unwrap();
        let mut faces = std::collections::HashSet::new();
        for weight in [FontWeight::NORMAL, FontWeight::BOLD] {
            for style in [FontStyle::Normal, FontStyle::Italic] {
                let requested = gpui_kit::Font {
                    weight,
                    style,
                    ..code.clone()
                };
                let face = text.font_id(&requested).unwrap();
                let advance = |ch| {
                    let glyph = text.glyph_for_char(face, ch).unwrap();
                    text.advance(face, glyph).unwrap().width
                };
                assert_eq!(advance('i'), advance('W'), "{weight:?} {style:?}");
                faces.insert(face);
            }
        }
        assert_eq!(faces.len(), 4, "each style has its own bundled face");
    }

    /// A code font query the test never answers ends once the stand-in's
    /// directory goes, as it does when a test fails before answering: it once
    /// polled for ever, and runs of failed tests left such processes behind.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_unanswered_code_font_query_ends_with_its_test() {
        let fake = StandIn::new();
        let mut query = fake.program()()
            .arg("monospace")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let started = std::time::Instant::now();
        while fake.code_font_queries() == 0 {
            assert!(started.elapsed() < std::time::Duration::from_secs(10));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        fake.abandon();
        let started = std::time::Instant::now();
        loop {
            if query.try_wait().unwrap().is_some() {
                break;
            }
            if started.elapsed() > std::time::Duration::from_secs(10) {
                query.kill().unwrap();
                panic!("the query kept polling after its directory went");
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// The interface's `.SystemUIFont` resolves, through the toolkit's
    /// `resolve_font`, to a face of its own at every weight the interface draws,
    /// each wider than the last, and to real italics.
    #[cfg(target_os = "linux")]
    #[test]
    fn bundled_interface_font_draws_each_weight_in_its_own_face() {
        use gpui_kit::{FontStyle, FontWeight, PlatformTextSystem as _};
        use gpui_wgpu::CosmicTextSystem;

        // The family the toolkit's Linux platform draws `.SystemUIFont` in.
        const SYSTEM_UI_FAMILY: &str = "IBM Plex Sans";
        let ui = gpui_kit::font(".SystemUIFont");
        // What a session without the installed family resolved before the
        // bundle: `.SystemUIFont` names a family that does not exist.
        let bare = CosmicTextSystem::new_without_system_fonts(SYSTEM_UI_FAMILY);
        assert!(bare.font_id(&ui).is_err());

        let platform =
            std::sync::Arc::new(CosmicTextSystem::new_without_system_fonts(SYSTEM_UI_FAMILY));
        platform.add_fonts(borrowed(&INTERFACE_FONT_FACES)).unwrap();
        let text = gpui_kit::TextSystem::new(platform.clone());
        let face = |weight, style| {
            text.resolve_font(&gpui_kit::Font {
                weight,
                style,
                ..ui.clone()
            })
        };
        let advance = |face| {
            let glyph = platform.glyph_for_char(face, 'm').unwrap();
            platform.advance(face, glyph).unwrap().width
        };
        let upright = [
            FontWeight::NORMAL,
            FontWeight::MEDIUM,
            FontWeight::SEMIBOLD,
            FontWeight::BOLD,
        ]
        .map(|weight| face(weight, FontStyle::Normal));
        for pair in upright.windows(2) {
            assert_ne!(pair[0], pair[1]);
            assert!(advance(pair[0]) < advance(pair[1]), "{pair:?}");
        }
        let italic =
            [FontWeight::NORMAL, FontWeight::BOLD].map(|weight| face(weight, FontStyle::Italic));
        let faces: std::collections::HashSet<_> = upright.iter().chain(&italic).collect();
        assert_eq!(faces.len(), INTERFACE_FONT_FACES.len());
    }

    /// Code text in the bundled family skips the features that keep a desktop
    /// family's ligatures off, and that changes no glyph in any bundled face
    /// (see [`BUNDLED_CODE_FAMILY`]).
    #[cfg(target_os = "linux")]
    #[test]
    fn bundled_code_font_draws_the_same_glyphs_without_features() {
        use crate::appearance::code_font_features_for;
        use gpui_kit::{FontFeatures, FontRun, FontStyle, FontWeight, PlatformTextSystem as _};
        use gpui_wgpu::CosmicTextSystem;

        let text = CosmicTextSystem::new_without_system_fonts("IBM Plex Sans");
        text.add_fonts(code_font_faces()).unwrap();
        let line = "fn f(a: &str) -> bool { a != \"--\" && b == c || d <= e >= f => g::h // www fi ffl \u{644}\u{627} }";
        let bundled = code_font_features_for(BUNDLED_CODE_FAMILY);
        let desktop = code_font_features_for("Desktop Mono");
        assert_ne!(bundled, desktop);
        for weight in [FontWeight::NORMAL, FontWeight::BOLD] {
            for style in [FontStyle::Normal, FontStyle::Italic] {
                let glyphs = |features: &FontFeatures| {
                    let font = gpui_kit::Font {
                        weight,
                        style,
                        features: features.clone(),
                        ..gpui_kit::font(BUNDLED_CODE_FAMILY)
                    };
                    let font_id = text.font_id(&font).unwrap();
                    let runs = [FontRun {
                        len: line.len(),
                        font_id,
                    }];
                    text.layout_line(line, gpui_kit::px(12.), &runs)
                        .runs
                        .into_iter()
                        .flat_map(|run| run.glyphs)
                        .map(|glyph| (glyph.id, glyph.index))
                        .collect::<Vec<_>>()
                };
                let drawn = glyphs(&bundled);
                assert_eq!(drawn, glyphs(&desktop), "{weight:?} {style:?}");
                // The comparison sees a feature that the faces do use.
                let discretionary = FontFeatures(std::sync::Arc::new(vec![("dlig".into(), 1)]));
                assert_ne!(drawn, glyphs(&discretionary), "{weight:?} {style:?}");
            }
        }
    }

    #[test]
    fn fontconfig_family_lists_keep_a_bounded_ordered_few() {
        assert_eq!(
            monospace_families("JetBrainsMono Nerd Font,JetBrainsMono NF\n"),
            ["JetBrainsMono Nerd Font", "JetBrainsMono NF"]
        );
        assert_eq!(
            monospace_families(" DejaVu Sans Mono , ,DejaVu Sans Mono"),
            ["DejaVu Sans Mono"]
        );
        assert!(monospace_families("").is_empty());
        assert!(monospace_families("bad\u{7}name").is_empty());
        assert!(monospace_families(&"x".repeat(129)).is_empty());
        let many = (0..20).map(|n| format!("Family {n}")).collect::<Vec<_>>();
        assert_eq!(monospace_families(&many.join(",")), many[..8]);
    }

    #[test]
    fn monospace_needs_one_positive_advance_for_every_sample() {
        assert_eq!(MONOSPACE_SAMPLE.chars().count(), 7);
        assert!(is_monospace(&[9.6; 7]));
        assert!(!is_monospace(&[3.4, 12.1, 9.6, 9.6, 4.0, 4.0, 4.2]));
        assert!(!is_monospace(&[0.0; 7]));
        assert!(!is_monospace(&[]));
    }

    /// A family must be one the toolkit loaded, looked up without touching a
    /// missing name, which the toolkit would cache as failed for the process.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_desktop_code_font_must_be_loaded() {
        use gpui_wgpu::CosmicTextSystem;

        let text = gpui_kit::TextSystem::new(std::sync::Arc::new(
            CosmicTextSystem::new_without_system_fonts("IBM Plex Sans"),
        ));
        text.add_fonts(code_font_faces()).unwrap();
        let names = |list: &[&str]| list.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        assert_eq!(
            desktop_code_font(&text, &names(&["Not Installed Mono", crate::mono()])),
            Ok(crate::mono().into())
        );
        assert_eq!(
            desktop_code_font(&text, &names(&["Not Installed Mono"])),
            Err(
                "Not Installed Mono is not among the fonts GitTurtle loaded; relaunch GitTurtle after installing it."
                    .into()
            )
        );
        assert_eq!(
            desktop_code_font(&text, &[]),
            Err("fontconfig names no monospace font.".into())
        );
    }

    /// A found family survives a theme change; a reply for a setting since
    /// turned off and on is dropped; off restores the bundled font.
    #[cfg(target_os = "linux")]
    #[gpui_kit::test]
    fn the_code_font_follows_the_setting_and_survives_theme_changes(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::component::Theme;

        cx.update(|cx| {
            gpui_kit::init(cx);
            let family = |cx: &gpui_kit::App| Theme::global(cx).mono_font_family.to_string();
            let generation = |cx: &gpui_kit::App| {
                cx.global::<CodeFont>()
                    .generation
                    .load(std::sync::atomic::Ordering::Acquire)
            };
            set_system_code_font(true, cx);
            assert_eq!(system_code_font(cx), SystemCodeFont::Pending);
            let first = generation(cx);
            assert!(apply_code_font(first, Ok("Desktop Mono".into()), cx));
            assert_eq!(
                system_code_font(cx),
                SystemCodeFont::Loaded("Desktop Mono".into())
            );
            assert_eq!(family(cx), "Desktop Mono");

            {
                use crate::appearance::PaletteExt as _;
                crate::appearance::ThemeChoice::Daylight
                    .palette()
                    .apply(true, None, cx);
            }
            assert_eq!(family(cx), "Desktop Mono");

            set_system_code_font(false, cx);
            assert_eq!(system_code_font(cx), SystemCodeFont::Off);
            assert_eq!(family(cx), crate::mono());
            assert!(!apply_code_font(first, Ok("Desktop Mono".into()), cx));
            set_system_code_font(true, cx);
            assert!(!apply_code_font(first, Ok("Desktop Mono".into()), cx));
            assert_eq!(family(cx), crate::mono());

            let reason = "Proportional Sans is not monospace.".to_string();
            assert!(apply_code_font(generation(cx), Err(reason.clone()), cx));
            assert_eq!(system_code_font(cx), SystemCodeFont::Unavailable(reason));
            assert_eq!(family(cx), crate::mono());
        });
    }

    #[test]
    fn gnome_manual_mode_follows_the_antialiasing_key() {
        assert_eq!(
            rendering_from_gnome(Some("manual"), Some("rgba")),
            Some(Subpixel)
        );
        assert_eq!(
            rendering_from_gnome(Some("manual"), Some("grayscale")),
            Some(Grayscale)
        );
        assert_eq!(
            rendering_from_gnome(Some("manual"), Some("none")),
            Some(Grayscale)
        );
        // Desktops without the GNOME 47 key still publish the low-level one.
        assert_eq!(rendering_from_gnome(None, Some("rgba")), Some(Subpixel));
        assert_eq!(
            rendering_from_gnome(None, Some("grayscale")),
            Some(Grayscale)
        );
    }

    #[test]
    fn gnome_automatic_mode_renders_grayscale_like_gtk4() {
        assert_eq!(
            rendering_from_gnome(Some("automatic"), Some("rgba")),
            Some(Grayscale)
        );
        assert_eq!(
            rendering_from_gnome(Some("automatic"), None),
            Some(Grayscale)
        );
    }

    #[test]
    fn unknown_gnome_values_defer_to_the_next_source() {
        assert_eq!(rendering_from_gnome(None, None), None);
        assert_eq!(rendering_from_gnome(Some("manual"), None), None);
        assert_eq!(rendering_from_gnome(Some("manual"), Some("lcd-v")), None);
        assert_eq!(
            rendering_from_gnome(Some("later"), Some("rgba")),
            Some(Subpixel)
        );
    }

    #[test]
    fn fontconfig_defaults_map_horizontal_stripes_only() {
        assert_eq!(rendering_from_fontconfig("True|1\n"), Some(Subpixel));
        assert_eq!(rendering_from_fontconfig("True|2"), Some(Subpixel));
        assert_eq!(rendering_from_fontconfig("True|3"), Some(Grayscale));
        assert_eq!(rendering_from_fontconfig("True|4"), Some(Grayscale));
        assert_eq!(rendering_from_fontconfig("True|0"), Some(Grayscale));
        assert_eq!(rendering_from_fontconfig("True|5"), Some(Grayscale));
        assert_eq!(rendering_from_fontconfig("False|1"), Some(Grayscale));
        assert_eq!(rendering_from_fontconfig(""), None);
        // What `fc-match` prints when no configuration sets either property.
        assert_eq!(rendering_from_fontconfig("|"), None);
        assert_eq!(rendering_from_fontconfig("True|"), None);
        assert_eq!(rendering_from_fontconfig("Maybe|1"), None);
        assert_eq!(rendering_from_fontconfig("True|rgb"), None);
        assert_eq!(rendering_from_fontconfig("True|9"), None);
        assert_eq!(rendering_from_fontconfig("True|1|5"), None);
    }

    #[test]
    fn resolution_prefers_desktop_then_fontconfig_then_grayscale() {
        let desktop = Observed {
            font_rendering: Some("manual".into()),
            antialiasing: Some("rgba".into()),
            text_scale: Some(1.25),
            fontconfig: Some("True|5".into()),
            ..Observed::default()
        };
        assert_eq!(
            desktop.resolve(true),
            DesktopText {
                rendering: Subpixel,
                text_scale: 1.25,
                code_font: None,
                display: Default::default(),
            }
        );
        let kde = Observed {
            fontconfig: Some("True|1".into()),
            ..Observed::default()
        };
        assert_eq!(kde.resolve(true).rendering, Subpixel);
        assert_eq!(Observed::default().resolve(true).rendering, Grayscale);
        // Resolution leaves the code font to the worker's own lookup.
        assert_eq!(Observed::default().resolve(true).code_font, None);
    }

    /// The mode `resolve` picks from the portal's two GNOME keys and
    /// fontconfig's `antialias|rgba` answer, each of which may be absent.
    fn rendering_for(
        font_rendering: Option<&str>,
        antialiasing: Option<&str>,
        fontconfig: Option<&str>,
    ) -> gpui_kit::TextRenderingMode {
        Observed {
            font_rendering: font_rendering.map(str::to_owned),
            antialiasing: antialiasing.map(str::to_owned),
            fontconfig: fontconfig.map(str::to_owned),
            ..Observed::default()
        }
        .resolve(false)
        .rendering
    }

    #[test]
    fn antialiasing_order_each_source_decides_once_the_earlier_ones_are_absent() {
        // Every source present, the first answering grayscale and the later
        // ones subpixel: `font-rendering` "automatic" decides.
        assert_eq!(
            rendering_for(Some("automatic"), Some("rgba"), Some("True|1")),
            Grayscale
        );
        // Without `font-rendering`, `font-antialiasing` decides.
        assert_eq!(rendering_for(None, Some("rgba"), Some("True|5")), Subpixel);
        assert_eq!(
            rendering_for(None, Some("grayscale"), Some("True|1")),
            Grayscale
        );
        // "manual" defers to `font-antialiasing`; without it, fontconfig decides.
        assert_eq!(
            rendering_for(Some("manual"), None, Some("True|1")),
            Subpixel
        );
        assert_eq!(
            rendering_for(Some("manual"), None, Some("True|5")),
            Grayscale
        );
        // No portal answer at all: fontconfig decides. This is the no-portal
        // evidence session, where Ubuntu's packaged 10-sub-pixel-rgb.conf
        // resolves `sans-serif` to `True|1`.
        assert_eq!(rendering_for(None, None, Some("True|1")), Subpixel);
        assert_eq!(rendering_for(None, None, Some("True|5")), Grayscale);
        // Without fontconfig as well, the answer is grayscale.
        assert_eq!(rendering_for(None, None, None), Grayscale);
        // Fontconfig absent while the portal answers: the portal decides.
        assert_eq!(rendering_for(Some("manual"), Some("rgba"), None), Subpixel);
        assert_eq!(rendering_for(Some("automatic"), None, None), Grayscale);
        assert_eq!(rendering_for(Some("manual"), None, None), Grayscale);
    }

    #[test]
    fn antialiasing_order_fontconfig_answers_grayscale_subpixel_or_nothing() {
        // Subpixel: antialiased with a horizontal RGB or BGR stripe.
        assert_eq!(rendering_for(None, None, Some("True|1")), Subpixel);
        assert_eq!(rendering_for(None, None, Some("True|2")), Subpixel);
        // Grayscale: unknown, vertical or no stripes, or no antialiasing.
        for answer in ["True|0", "True|3", "True|4", "True|5", "False|1"] {
            assert_eq!(
                rendering_for(None, None, Some(answer)),
                Grayscale,
                "{answer}"
            );
        }
        // Nothing: no answer, or one that does not parse, falls to grayscale.
        for answer in ["", "Maybe|1", "True|rgb", "True|9", "True|1|5"] {
            assert_eq!(
                rendering_for(None, None, Some(answer)),
                Grayscale,
                "{answer:?}"
            );
        }
        assert_eq!(rendering_for(None, None, None), Grayscale);
        // An invalid GNOME value does not stop fontconfig from answering.
        assert_eq!(
            rendering_for(Some("manual"), Some("lcd-v"), Some("True|1")),
            Subpixel
        );
    }

    #[test]
    fn antialiasing_order_gnome_keys_win_over_fontconfig() {
        for fontconfig in [Some("True|1"), Some("True|5"), Some("False|0"), None] {
            assert_eq!(
                rendering_for(Some("manual"), Some("grayscale"), fontconfig),
                Grayscale,
                "{fontconfig:?}"
            );
            assert_eq!(
                rendering_for(Some("manual"), Some("rgba"), fontconfig),
                Subpixel,
                "{fontconfig:?}"
            );
            assert_eq!(
                rendering_for(Some("manual"), Some("none"), fontconfig),
                Grayscale,
                "{fontconfig:?}"
            );
            assert_eq!(
                rendering_for(Some("automatic"), Some("rgba"), fontconfig),
                Grayscale,
                "{fontconfig:?}"
            );
        }
    }

    #[test]
    fn text_scaling_applies_on_wayland_only_and_stays_bounded() {
        let observed = Observed {
            text_scale: Some(1.5),
            ..Observed::default()
        };
        assert_eq!(observed.resolve(true).text_scale, 1.5);
        // The X11 backend already scales the window through Xft.dpi.
        assert_eq!(observed.resolve(false).text_scale, 1.0);
        let huge = Observed {
            text_scale: Some(40.0),
            ..Observed::default()
        };
        assert_eq!(huge.resolve(true).text_scale, 3.0);
        let broken = Observed {
            text_scale: Some(f64::NAN),
            ..Observed::default()
        };
        assert_eq!(broken.resolve(true).text_scale, 1.0);
        assert_eq!(Observed::default().resolve(true).text_scale, 1.0);
    }

    /// Any one motion source reduces motion and either contrast source asks
    /// for more contrast; unknown values and absent keys ask for nothing.
    #[test]
    fn display_preferences_take_any_source_that_asks_and_nothing_unknown() {
        use crate::native_accessibility::DisplayPreferences;
        let none = DisplayPreferences::default();
        let motion = DisplayPreferences {
            reduce_motion: true,
            ..none
        };
        let contrast = DisplayPreferences {
            increase_contrast: true,
            ..none
        };
        let both = DisplayPreferences {
            reduce_motion: true,
            increase_contrast: true,
            reduce_transparency: false,
        };
        let display = |observed: Observed| {
            let resolved = observed.resolve(true).display;
            assert_eq!(resolved, observed.display(), "the snapshot carries it");
            resolved
        };
        let reduced = |value: u32| Observed {
            reduced_motion: Some(value),
            ..Observed::default()
        };
        let gnome = |value: &str| Observed {
            gnome_reduced_motion: Some(value.into()),
            ..Observed::default()
        };
        let animations = |value: bool| Observed {
            enable_animations: Some(value),
            ..Observed::default()
        };
        let appearance_contrast = |value: u32| Observed {
            contrast: Some(value),
            ..Observed::default()
        };
        let high_contrast = |value: bool| Observed {
            high_contrast: Some(value),
            ..Observed::default()
        };

        // Every key absent, as on a desktop with no portal.
        assert_eq!(display(Observed::default()), none);
        // Each source alone, on and off.
        assert_eq!(display(reduced(1)), motion);
        assert_eq!(display(reduced(0)), none);
        assert_eq!(display(gnome("reduce")), motion);
        assert_eq!(display(gnome("no-preference")), none);
        assert_eq!(display(animations(false)), motion);
        assert_eq!(display(animations(true)), none);
        assert_eq!(display(appearance_contrast(1)), contrast);
        assert_eq!(display(appearance_contrast(0)), none);
        assert_eq!(display(high_contrast(true)), contrast);
        assert_eq!(display(high_contrast(false)), none);
        // Unknown values are no preference.
        for value in [2, 99, u32::MAX] {
            assert_eq!(display(reduced(value)), none, "reduced-motion {value}");
            assert_eq!(
                display(appearance_contrast(value)),
                none,
                "contrast {value}"
            );
        }
        for value in ["", "Reduce", "reduced", "1"] {
            assert_eq!(display(gnome(value)), none, "{value:?}");
        }
        // One source asking is enough, whatever the others say.
        assert_eq!(
            display(Observed {
                reduced_motion: Some(0),
                gnome_reduced_motion: Some("reduce".into()),
                enable_animations: Some(true),
                ..Observed::default()
            }),
            motion
        );
        assert_eq!(
            display(Observed {
                reduced_motion: Some(1),
                gnome_reduced_motion: Some("no-preference".into()),
                enable_animations: Some(true),
                ..Observed::default()
            }),
            motion
        );
        assert_eq!(
            display(Observed {
                reduced_motion: Some(2),
                gnome_reduced_motion: Some("no-preference".into()),
                enable_animations: Some(false),
                ..Observed::default()
            }),
            motion
        );
        assert_eq!(
            display(Observed {
                contrast: Some(0),
                high_contrast: Some(true),
                ..Observed::default()
            }),
            contrast
        );
        assert_eq!(
            display(Observed {
                contrast: Some(1),
                high_contrast: Some(false),
                ..Observed::default()
            }),
            contrast
        );
        assert_eq!(
            display(Observed {
                reduced_motion: Some(1),
                contrast: Some(1),
                gnome_reduced_motion: Some("reduce".into()),
                high_contrast: Some(true),
                enable_animations: Some(false),
                ..Observed::default()
            }),
            both
        );
        // GNOME 49 has no `reduced-motion` key, and xdg-desktop-portal-gtk
        // publishes no appearance `reduced-motion`: `enable-animations` alone
        // decides.
        let gnome_49 = |enable_animations| Observed {
            font_rendering: Some("automatic".into()),
            contrast: Some(0),
            high_contrast: Some(false),
            enable_animations: Some(enable_animations),
            ..Observed::default()
        };
        assert_eq!(display(gnome_49(false)), motion);
        assert_eq!(display(gnome_49(true)), none);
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
            cx.update(|_, cx| apply(reducing_motion(reduce), cx));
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

        cx.update(|_, cx| apply(reducing_motion(false), cx));
        cx.update(|_, cx| cx.set_reduce_motion(true));
        reactivate(cx);
        assert!(!cx.read(|cx| cx.reduce_motion()), "the desktop's answer");
    }

    #[gpui_kit::test]
    async fn set_custom_code_font_handles_empty_and_resets_cleanly(
        cx: &mut gpui_kit::TestAppContext,
    ) {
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

    #[test]
    fn hyprland_animations_ipc_and_signature_validation() {
        assert_eq!(
            parse_hyprland_animations_json(
                br#"{"option":"animations:enabled","bool":false,"set":true}"#
            ),
            Some(false)
        );
        assert_eq!(
            parse_hyprland_animations_json(
                br#"{"option":"animations:enabled","bool":true,"set":true}"#
            ),
            Some(true)
        );
        assert_eq!(
            parse_hyprland_animations_json(
                br#"{"option":"animations:enabled","int":0,"set":true}"#
            ),
            Some(false)
        );
        assert_eq!(
            parse_hyprland_animations_json(
                br#"{"option":"animations:enabled","int":1,"set":true}"#
            ),
            Some(true)
        );
        assert_eq!(
            parse_hyprland_animations_json(
                br#"{"option":"animations:enabled","bool":"false","set":true}"#
            ),
            None
        );
        assert_eq!(
            parse_hyprland_animations_json(br#"{"option":"animations:enabled","set":true}"#),
            None
        );
        assert_eq!(parse_hyprland_animations_json(b"not json"), None);

        assert!(valid_hyprland_signature("abc123_456-def"));
        assert!(!valid_hyprland_signature(""));
        assert!(!valid_hyprland_signature("../escape"));
        assert!(!valid_hyprland_signature("a/b"));
        assert!(!valid_hyprland_signature("a\0b"));

        let reduced = Observed {
            hyprland_animations: Some(false),
            ..Observed::default()
        };
        assert!(reduced.display().reduce_motion);

        // Explicit portal no-preference (0) takes precedence over Hyprland fallback.
        let portal_explicit = Observed {
            reduced_motion: Some(0),
            hyprland_animations: Some(false),
            ..Observed::default()
        };
        assert!(!portal_explicit.display().reduce_motion);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn hyprland_ipc_socket_round_trip() {
        use std::io::{Read as _, Write as _};
        use std::os::unix::net::UnixListener;

        for payload in [
            br#"{"option":"animations:enabled","bool":false,"set":true}"#.as_slice(),
            br#"{"option":"animations:enabled","int":0,"set":true}"#.as_slice(),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let sock = dir.path().join(".socket.sock");
            let listener = UnixListener::bind(&sock).unwrap();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut req = Vec::new();
                stream.read_to_end(&mut req).unwrap();
                assert_eq!(req, b"j/getoption animations:enabled");
                stream.write_all(payload).unwrap();
            });
            assert_eq!(query_hyprland_animations_at(&sock), Some(false));
            server.join().unwrap();
        }

        // Refuses non-socket files cleanly.
        let dir = tempfile::tempdir().unwrap();
        let reg = dir.path().join("regular");
        std::fs::write(&reg, b"{}").unwrap();
        assert_eq!(query_hyprland_animations_at(&reg), None);
    }

    #[test]
    fn kcmfonts_dpi_parsing_and_wayland_fallback() {
        let ini = "[General]\nforceFontDPI=120\n";
        assert!((parse_kcmfonts_scale(ini).unwrap() - 1.25).abs() < 1e-6);
        assert_eq!(parse_kcmfonts_scale("[General]\nforceFontDPI=0\n"), None);
        assert_eq!(parse_kcmfonts_scale("[Other]\nforceFontDPI=144\n"), None);

        let observed = Observed {
            kde_text_scale: Some(1.25),
            ..Observed::default()
        };
        assert!((observed.resolve(true).text_scale - 1.25).abs() < 1e-6);
        assert!((observed.resolve(false).text_scale - 1.0).abs() < 1e-6);

        let gnome_wins = Observed {
            text_scale: Some(1.5),
            kde_text_scale: Some(1.25),
            ..Observed::default()
        };
        assert!((gnome_wins.resolve(true).text_scale - 1.5).abs() < 1e-6);
    }

    #[test]
    fn monospace_tolerance_accepts_nerd_font_rounding_and_rejects_proportional() {
        assert!(is_monospace(&[9.6, 9.8, 9.6, 9.4, 9.6, 9.6, 9.7]));
        assert!(!is_monospace(&[3.4, 12.1, 9.6, 9.6, 4.0, 4.0, 4.2]));
    }

    #[cfg(target_os = "linux")]
    #[gpui_kit::test]
    fn fontconfig_live_reloads_missing_monospace_font_faces(cx: &mut gpui_kit::TestAppContext) {
        use gpui_wgpu::CosmicTextSystem;
        use std::os::unix::fs::PermissionsExt as _;
        use std::sync::Arc;
        use std::sync::atomic::AtomicU64;

        let dir = tempfile::tempdir().unwrap();
        let font_file = dir.path().join("DejaVuSansMono.ttf");
        std::fs::write(&font_file, CODE_FONT_FACES[0]).unwrap();
        let script = dir.path().join("fake-fc-match.sh");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nif [ \"$2\" = \"%{{family}}\" ]; then\n  printf '%s' '{}'\nelse\n  printf '%s' '{}'\nfi\n",
                BUNDLED_CODE_FAMILY,
                font_file.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

        let text = gpui_kit::TextSystem::new(Arc::new(CosmicTextSystem::new_without_system_fonts(
            "IBM Plex Sans",
        )));
        assert!(
            desktop_code_font(&text, &[BUNDLED_CODE_FAMILY.to_owned()]).is_err(),
            "starts without the code font loaded"
        );
        let script_path = script;
        let mut fc = portal::Fontconfig::with_program(
            Box::new(move || std::process::Command::new(&script_path)),
            Arc::new(AtomicU64::new(1)),
            Arc::new(text),
        );
        let executor = cx.executor();
        let result = Arc::new(std::sync::Mutex::new(None));
        let slot = result.clone();
        let lookup = executor.clone();
        executor
            .spawn(async move {
                *slot.lock().unwrap() = Some(fc.code_font(&lookup).await);
            })
            .detach();
        for _ in 0..200 {
            pass_real_time(&executor);
            if result.lock().unwrap().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            result.lock().unwrap().take(),
            Some(Some((1, Ok(BUNDLED_CODE_FAMILY.into()))))
        );
    }
}
