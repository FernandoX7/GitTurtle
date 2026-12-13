//! The Omarchy theme (Linux): the desktop's current Omarchy theme as a GitTurtle palette.
//!
//! Omarchy keeps the applied theme under `~/.local/state/omarchy/current/`: `theme/` holds
//! its files, `colors.toml` among them, `theme.name` its name, and `background` links the
//! wallpaper. `omarchy-theme-set` removes `theme/`, moves the next theme into place, and only
//! then rewrites `theme.name`.
//!
//! Nothing here writes or spawns a process. Before the application starts, a first launch
//! (no preference store) checks once, beside that store's own read, whether `colors.toml` is
//! a file ([`desktop_runs_omarchy`]), and starts with the Omarchy theme when it is. Every
//! other read runs on the background executor: once at launch, when a window regains focus, when the theme is chosen (which applies only what
//! that read finds), when a watch starts, and, while the theme is selected or Settings is
//! open (starting while it shows the card), once the writes of a switch settle under a
//! non-recursive watch of `current/`.
//! [`Omarchy`] is the one owner of what the reads found. The picker card, the Follow system
//! switch and `apply_appearance` all read it, and it changes (notifying its observers) only
//! when what it holds changes, so a reread that finds the same theme applies nothing.

pub use gitturtle_theme::omarchy as palette;

use super::Palette;
use super::custom::{ResolvedTheme, ThemeSelection};
use futures::{StreamExt as _, channel::mpsc, channel::oneshot, future::Either};
use gpui_kit::{App, AsyncApp, Global, Task};
#[cfg(test)]
use palette::MAX_NAME_BYTES;
use palette::Mapped;
use palette::{
    COLORS_FILE, LIGHT_MARKER, MAX_NAME_FILE_BYTES, NAME_FILE, THEME_DIRECTORY, default_root,
    display_name,
};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A switch's writes settle when this passes without another (the local-refresh quiet period).
pub const QUIET_PERIOD: Duration = Duration::from_millis(250);
/// A stream of writes that never settles is read after this anyway.
const LONGEST_SETTLE: Duration = Duration::from_secs(2);
/// How long launch waits for the first read before opening the window.
const STARTUP_WAIT: Duration = Duration::from_millis(200);

/// What one read of `current/` found.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    /// `colors.toml` is a regular file, so Settings offers the card.
    pub available: bool,
    /// The title-cased `theme.name`, when it holds a usable name.
    pub name: Option<String>,
    /// The mapped palette, or why there is none.
    pub outcome: Result<Mapped, String>,
}

/// Read, parse and map the theme under `root`, timing it for `gitturtle.omarchy_reread_ms`.
pub fn read(root: &Path) -> Reading {
    let started = Instant::now();
    let name = read_name(&root.join(NAME_FILE));
    let theme = root.join(THEME_DIRECTORY);
    let reading = match read_colors(&theme.join(COLORS_FILE)) {
        Ok(bytes) => {
            // `omarchy-theme-color` tests it with `-f`: a regular file, links followed.
            let light = std::fs::metadata(theme.join(LIGHT_MARKER))
                .is_ok_and(|metadata| metadata.is_file());
            Reading {
                available: true,
                name,
                outcome: palette::parse(&bytes, light).map(|colors| palette::map(&colors)),
            }
        }
        Err((available, problem)) => Reading {
            available,
            name,
            outcome: Err(problem),
        },
    };
    if crate::trace_enabled() {
        eprintln!(
            "gitturtle.omarchy_reread_ms={:.3}",
            started.elapsed().as_secs_f64() * 1000.
        );
    }
    reading
}

/// Why a bounded read returned nothing.
enum Unread {
    /// A directory, FIFO, device or socket.
    NotRegular,
    Io(std::io::Error),
}

impl From<std::io::Error> for Unread {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// Open `path` as a regular file, following links, and read at most `limit` bytes plus one.
/// A directory, FIFO or device is refused before it is opened and again after, and the
/// nonblocking open keeps a FIFO swapped in between from stalling the read.
fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, Unread> {
    use std::os::unix::fs::OpenOptionsExt as _;
    if !std::fs::metadata(path)?.is_file() {
        return Err(Unread::NotRegular);
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(Unread::NotRegular);
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// `colors.toml`'s bytes, or whether the card is still offered and why the file cannot be
/// used. Only a missing file or one that is not regular withdraws the card; any other
/// failure, such as a permission problem, keeps it with the error's kind.
fn read_colors(path: &Path) -> Result<Vec<u8>, (bool, String)> {
    match read_bounded(path, palette::MAX_COLORS_BYTES) {
        Ok(bytes) => Ok(bytes),
        Err(Unread::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            Err((false, format!("{COLORS_FILE} is missing")))
        }
        Err(Unread::NotRegular) => Err((false, format!("{COLORS_FILE} is not a regular file"))),
        Err(Unread::Io(error)) => Err((
            true,
            format!("{COLORS_FILE} could not be read ({})", error.kind()),
        )),
    }
}

/// `theme.name` title-cased for the card ("tokyo-night" → "Tokyo Night"), bounded to
/// [`MAX_NAME_BYTES`]; `None` when it is missing, empty, too long, not UTF-8 or not one line.
fn read_name(path: &Path) -> Option<String> {
    let bytes = read_bounded(path, MAX_NAME_FILE_BYTES).ok()?;
    if bytes.len() > MAX_NAME_FILE_BYTES {
        return None;
    }
    display_name(std::str::from_utf8(&bytes).ok()?)
}

/// What the reads found: the one owner the picker card, the Follow system switch and the
/// application path read. It changes only when what it holds does.
pub struct Omarchy {
    shown: Shown,
    /// Bumped with every change of `shown`.
    revision: u64,
    /// When the read behind the latest change reached the UI thread.
    arrived: Option<Instant>,
}

impl Global for Omarchy {}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// No read has finished yet.
    pub pending: bool,
    pub available: bool,
    pub name: Option<String>,
    pub problem: Option<String>,
    /// The last palette read successfully this session, and the name read with it.
    pub last_good: Option<(Mapped, Option<String>)>,
}

impl Shown {
    /// The state after `reading`: its availability, name and problem, and its palette when it
    /// has one. A reading without one keeps the last good palette.
    pub fn after(&self, reading: Reading) -> Self {
        let (problem, last_good) = match reading.outcome {
            Ok(mapped) => (None, Some((mapped, reading.name.clone()))),
            Err(problem) => (Some(problem), self.last_good.clone()),
        };
        Self {
            pending: false,
            available: reading.available,
            name: reading.name,
            problem,
            last_good,
        }
    }

    /// The card's description line, short enough for the card: what it follows, or, while
    /// it is unavailable (which the name line says), the palette that stays in use. The
    /// reason is [`Card::reason`].
    pub fn description(&self) -> String {
        self.fallback().unwrap_or_else(|| self.following())
    }

    /// The whole state in one sentence, reason included: the card's tooltip.
    pub fn status(&self) -> String {
        match (&self.problem, self.fallback()) {
            (Some(problem), Some(kept)) => format!("Unavailable: {problem}. {kept}."),
            _ => self.following(),
        }
    }

    fn following(&self) -> String {
        if self.pending {
            return "Reading your theme…".into();
        }
        self.name.as_ref().map_or_else(
            || "Follows your desktop".into(),
            |name| format!("Follows {name}"),
        )
    }

    /// Which palette stays in use while the theme cannot be read, or `None` when it can.
    pub fn fallback(&self) -> Option<String> {
        if self.pending || self.problem.is_none() {
            return None;
        }
        Some(match &self.last_good {
            None => format!("Using {}", super::ThemeChoice::default().label()),
            Some((_, Some(name))) => format!("Keeping {name}"),
            Some((_, None)) => "Keeping the last colors".into(),
        })
    }
}

/// The machinery behind [`Omarchy`]: the reread queue and the watch.
pub struct Follower {
    root: PathBuf,
    /// Whether `root` tracks [`default_root`] dynamically across focus
    /// refreshes and rereads (true in production, false for injected test roots).
    uses_default_root: bool,
    /// The latest reread started; a result from an older one is dropped.
    pub generation: u64,
    requests: mpsc::UnboundedSender<Request>,
    /// The Omarchy theme is selected.
    following: bool,
    /// Settings is open, so the card, while offered, shows what the latest read found.
    showing: bool,
    pub watch: Watch,
    /// Bumped whenever the watch starts or stops, so a watcher that finishes starting after
    /// that is dropped, and a lost watch is only the current one.
    epoch: u64,
    /// Choices of the card waiting for a read that starts after the generation beside each
    /// ([`read_now`]).
    waiting: Vec<(u64, oneshot::Sender<()>)>,
    /// Launch's wait for the first read.
    ready: Option<oneshot::Sender<()>>,
    _rereads: Task<()>,
    /// Test-only: the paths of every event the watcher delivered, whether or not it asked
    /// for a reread, in delivery order.
    #[cfg(any(test, feature = "test-support"))]
    pub delivered: Delivered,
}

impl Global for Follower {}

#[cfg(any(test, feature = "test-support"))]
pub type Delivered = std::sync::Arc<std::sync::Mutex<Vec<PathBuf>>>;

pub enum Watch {
    Off,
    Starting,
    On(#[expect(dead_code, reason = "held so the watch lasts")] notify::RecommendedWatcher),
    /// Neither `current/` nor its parent `omarchy/` could be watched; focus return tries again.
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Request {
    /// Read once the writes under `current/` settle.
    Settled,
    /// Read now: launch, focus return, or the theme was just selected. While writes are
    /// settling it joins them instead.
    Now,
    /// `current/` itself was created, removed, or atomically replaced inside its parent
    /// `omarchy/` directory: read once the writes settle and reattach the watcher so
    /// subsequent switches inside the new `current/` inode still trigger live reloads.
    Reattach(u64),
    /// `current/` was removed or moved away without a parent watcher covering it: read once
    /// the writes settle and mark the watch failed so the next focus return watches again.
    Lost(u64),
}

/// Launch's wait for the first read (see [`ready`]).
pub struct Initial(pub Option<oneshot::Receiver<()>>);

/// Read the desktop's Omarchy theme and follow it while it is `selected`.
pub fn start(selected: bool, cx: &mut App) -> Initial {
    let initial = install_with_mode(default_root(), true, cx);
    follow(selected, cx);
    if selected { initial } else { Initial(None) }
}

/// [`start`] for an explicit `root` (used by tests). Launch waits only for a read it will
/// apply: with another theme selected, the first read still offers the card, but nothing
/// waits for it.
#[cfg(any(test, feature = "test-support"))]
pub fn start_at(root: Option<PathBuf>, selected: bool, cx: &mut App) -> Initial {
    let initial = install(root, cx);
    follow(selected, cx);
    if selected { initial } else { Initial(None) }
}

/// Launch waits this long at most for the first read, so the first frame already shows a
/// selected Omarchy theme.
pub async fn ready(initial: Initial, cx: &AsyncApp) {
    if let Some(first) = initial.0 {
        let deadline = cx.background_executor().timer(STARTUP_WAIT);
        futures::future::select(first, deadline).await;
    }
}

/// Own the state for `root` (the directory standing in for `current/`) and start its first
/// read. Without a root nothing is read and no card is offered.
#[cfg(any(test, feature = "test-support"))]
pub fn install(root: Option<PathBuf>, cx: &mut App) -> Initial {
    install_with_mode(root, false, cx)
}

fn install_with_mode(root: Option<PathBuf>, uses_default_root: bool, cx: &mut App) -> Initial {
    let Some(root) = root else {
        return Initial(None);
    };
    let (requests, receiver) = mpsc::unbounded();
    let (ready, first) = oneshot::channel();
    let _ = requests.unbounded_send(Request::Now);
    let rereads = cx.spawn(async move |cx| reread(receiver, cx).await);
    cx.set_global(Follower {
        root,
        uses_default_root,
        generation: 0,
        requests,
        following: false,
        showing: false,
        watch: Watch::Off,
        epoch: 0,
        waiting: Vec::new(),
        ready: Some(ready),
        _rereads: rereads,
        #[cfg(any(test, feature = "test-support"))]
        delivered: Default::default(),
    });
    cx.set_global(Omarchy {
        shown: Shown {
            pending: true,
            ..Shown::default()
        },
        revision: 0,
        arrived: None,
    });
    Initial(Some(first))
}

/// One reread at a time: a watched write waits for the quiet period, which each further
/// write restarts, up to [`LONGEST_SETTLE`]; a `Now` reads at once, or joins a quiet period
/// already running, so a focus return in the middle of a switch never reads it half done.
/// Everything queued meanwhile joins that reread.
async fn reread(mut requests: mpsc::UnboundedReceiver<Request>, cx: &mut AsyncApp) {
    while let Some(request) = requests.next().await {
        if let Request::Lost(epoch) | Request::Reattach(epoch) = request {
            let stale = cx.update(|cx| {
                cx.try_global::<Follower>()
                    .is_some_and(|follower| follower.epoch != epoch)
            });
            if stale {
                continue;
            }
        }
        let mut lost = Vec::new();
        let mut reattach = Vec::new();
        match request {
            Request::Lost(epoch) => lost.push(epoch),
            Request::Reattach(epoch) => reattach.push(epoch),
            Request::Settled | Request::Now => {}
        }
        if request != Request::Now {
            let executor = cx.background_executor().clone();
            let first = executor.now();
            let mut quiet = executor.timer(QUIET_PERIOD);
            loop {
                match futures::future::select(requests.next(), &mut quiet).await {
                    Either::Left((None, _)) => return,
                    Either::Right(_) => break,
                    Either::Left((Some(request), _)) => {
                        match request {
                            Request::Lost(epoch) => lost.push(epoch),
                            Request::Reattach(epoch) => reattach.push(epoch),
                            Request::Settled | Request::Now => {}
                        }
                        if executor.now().duration_since(first) >= LONGEST_SETTLE {
                            break;
                        }
                        if request != Request::Now {
                            quiet = executor.timer(QUIET_PERIOD);
                        }
                    }
                }
            }
        }
        while let Ok(request) = requests.try_recv() {
            match request {
                Request::Lost(epoch) => lost.push(epoch),
                Request::Reattach(epoch) => reattach.push(epoch),
                Request::Settled | Request::Now => {}
            }
        }
        for epoch in lost {
            cx.update(|cx| lose_watch(epoch, cx));
        }
        let Some((generation, root, uses_default_root)) = cx.update(begin) else {
            return;
        };
        let (resolved_root, reading) = cx
            .background_executor()
            .spawn(async move {
                let active_root = if uses_default_root {
                    default_root().unwrap_or(root)
                } else {
                    root
                };
                let reading = read(&active_root);
                (active_root, reading)
            })
            .await;
        cx.update(|cx| {
            let root_changed = cx.try_global::<Follower>().is_some_and(|follower| {
                follower.uses_default_root && follower.root != resolved_root
            });
            if root_changed {
                cx.global_mut::<Follower>().root = resolved_root;
            }
            finish(generation, reading, cx);
            if root_changed
                && cx.try_global::<Follower>().is_some_and(|follower| {
                    !matches!(follower.watch, Watch::Off) && wanted(follower, cx)
                })
            {
                start_watch(cx);
            } else {
                for epoch in reattach {
                    reattach_watch(epoch, cx);
                }
            }
        });
    }
}

/// The watch of `epoch` lost `current/`: mark it failed, so the next focus return watches
/// the directory again, unless the watch has stopped or started again since.
fn lose_watch(epoch: u64, cx: &mut App) {
    if cx
        .try_global::<Follower>()
        .is_some_and(|follower| follower.epoch == epoch && !matches!(follower.watch, Watch::Off))
    {
        cx.global_mut::<Follower>().watch = Watch::Failed;
    }
}

/// `current/` was created, removed, or atomically replaced inside its watched parent
/// directory: restart the watch so it attaches to the new `current/` inode (if present)
/// while keeping the parent watched.
fn reattach_watch(epoch: u64, cx: &mut App) {
    if cx.try_global::<Follower>().is_some_and(|follower| {
        follower.epoch == epoch && !matches!(follower.watch, Watch::Off) && wanted(follower, cx)
    }) {
        start_watch(cx);
    }
}

/// Start a reread: its generation, the current root, and whether to re-resolve default roots
/// off the UI thread.
fn begin(cx: &mut App) -> Option<(u64, PathBuf, bool)> {
    cx.has_global::<Follower>().then(|| {
        let follower = cx.global_mut::<Follower>();
        follower.generation += 1;
        (
            follower.generation,
            follower.root.clone(),
            follower.uses_default_root,
        )
    })
}

/// Take a reread's result. A result from an older reread than the latest one started is
/// dropped, and one that changes nothing leaves [`Omarchy`] untouched.
fn finish(generation: u64, reading: Reading, cx: &mut App) {
    let Some(follower) = cx.try_global::<Follower>() else {
        return;
    };
    if follower.generation != generation {
        return;
    }
    let follower = cx.global_mut::<Follower>();
    if let Some(ready) = follower.ready.take() {
        let _ = ready.send(());
    }
    // Answered once the result below is held, so a choice applies what this read found.
    let (answered, waiting) = std::mem::take(&mut follower.waiting)
        .into_iter()
        .partition::<Vec<_>, _>(|(after, _)| *after < generation);
    follower.waiting = waiting;
    if let Some(state) = cx.try_global::<Omarchy>() {
        let shown = state.shown.after(reading);
        if shown != state.shown {
            let state = cx.global_mut::<Omarchy>();
            state.shown = shown;
            state.revision += 1;
            state.arrived = Some(Instant::now());
        }
    }
    for (_, answer) in answered {
        let _ = answer.send(());
    }
    // Whether the card is offered may have changed.
    sync_watch(cx);
}

/// Start a read for a choice of the card: the receiver resolves once a read that started
/// after this call has been taken, so the choice applies what `current/` holds now rather
/// than what an earlier read found. A read already under way finishes first, and a watched
/// switch still settling is joined, as focus return joins it. `None` without the reader.
pub fn read_now(cx: &mut App) -> Option<oneshot::Receiver<()>> {
    cx.try_global::<Follower>()?;
    let follower = cx.global_mut::<Follower>();
    let (answer, answered) = oneshot::channel();
    follower.waiting.push((follower.generation, answer));
    let _ = follower.requests.unbounded_send(Request::Now);
    Some(answered)
}

/// Follow the Omarchy theme while it is `selected`: watch `current/`, which reads it again
/// when the watch starts, so a theme changed while nothing watched is picked up.
pub fn follow(selected: bool, cx: &mut App) {
    let Some(follower) = cx.try_global::<Follower>() else {
        return;
    };
    if follower.following == selected {
        return;
    }
    cx.global_mut::<Follower>().following = selected;
    sync_watch(cx);
}

/// Settings opened or closed. While it is open and the card is offered, `current/` is
/// watched as for a selected theme, so the card's caption and miniature stay current; a
/// reread then applies nothing unless the theme is selected. The watch lasts while Settings
/// stays open, even when the card goes ([`wanted`]).
pub fn show(open: bool, cx: &mut App) {
    let Some(follower) = cx.try_global::<Follower>() else {
        return;
    };
    if follower.showing == open {
        return;
    }
    cx.global_mut::<Follower>().showing = open;
    sync_watch(cx);
}

/// Whether `current/` is watched: while the theme is selected, and while Settings is open.
/// Settings starts a watch only while it offers the card, which it does while `colors.toml`
/// is there, but keeps one already running when the card goes: a read that lands between a
/// switch removing `theme/` and moving the next one into place (a pause longer than the
/// quiet period, or a migration of Omarchy's state) withdraws the card, and the watch then
/// sees the theme come back. Closing Settings drops it unless the theme is selected.
fn wanted(follower: &Follower, cx: &App) -> bool {
    follower.following
        || (follower.showing
            && (!matches!(follower.watch, Watch::Off)
                || cx
                    .try_global::<Omarchy>()
                    .is_some_and(|state| state.shown.available)))
}

/// Start or stop the watch to match [`wanted`]. A watch that starts reads `current/` once,
/// because it sees nothing that happened before it.
fn sync_watch(cx: &mut App) {
    let Some(follower) = cx.try_global::<Follower>() else {
        return;
    };
    let wanted = wanted(follower, cx);
    if wanted == !matches!(follower.watch, Watch::Off) {
        return;
    }
    let follower = cx.global_mut::<Follower>();
    follower.epoch += 1;
    follower.watch = Watch::Off;
    if wanted {
        let _ = follower.requests.unbounded_send(Request::Now);
        start_watch(cx);
    }
}

/// A window regained focus: read again, and retry a watch that could not start.
pub fn refresh(cx: &mut App) {
    if !cx.has_global::<Follower>() {
        return;
    }
    let retry = {
        let follower = cx.global_mut::<Follower>();
        let _ = follower.requests.unbounded_send(Request::Now);
        matches!(follower.watch, Watch::Failed)
    };
    if retry {
        start_watch(cx);
    }
}

/// Create the watcher on the background executor: setting it up touches the filesystem.
fn start_watch(cx: &mut App) {
    let follower = cx.global_mut::<Follower>();
    follower.watch = Watch::Starting;
    follower.epoch += 1;
    let epoch = follower.epoch;
    let root = follower.root.clone();
    let requests = follower.requests.clone();
    #[cfg(any(test, feature = "test-support"))]
    let delivered = follower.delivered.clone();
    let starting = cx.background_executor().spawn(async move {
        watch(
            root,
            epoch,
            requests,
            #[cfg(any(test, feature = "test-support"))]
            delivered,
        )
    });
    cx.spawn(async move |cx| {
        let watcher = starting.await;
        cx.update(|cx| {
            if !cx.has_global::<Follower>() {
                return;
            }
            let follower = cx.global_mut::<Follower>();
            if follower.epoch == epoch && matches!(follower.watch, Watch::Starting) {
                follower.watch = watcher.map_or(Watch::Failed, Watch::On);
            }
        });
    })
    .detach();
}

fn watch(
    root: PathBuf,
    epoch: u64,
    requests: mpsc::UnboundedSender<Request>,
    #[cfg(any(test, feature = "test-support"))] delivered: Delivered,
) -> notify::Result<notify::RecommendedWatcher> {
    use notify::Watcher as _;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let watched = root.clone();
    let watched_parent = root
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf);
    let has_parent_watch = Arc::new(AtomicBool::new(watched_parent.is_some()));
    let parent_watched_flag = Arc::clone(&has_parent_watch);
    let event_parent = watched_parent.clone();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let request = match &event {
            Ok(event)
                if event_parent
                    .as_deref()
                    .is_some_and(|parent| lost(parent, event)) =>
            {
                Some(Request::Lost(epoch))
            }
            Ok(event) if root_replaced(&watched, event) => {
                if parent_watched_flag.load(Ordering::Acquire) {
                    Some(Request::Reattach(epoch))
                } else if lost(&watched, event) {
                    Some(Request::Lost(epoch))
                } else {
                    Some(Request::Settled)
                }
            }
            Ok(event) => settles(&watched, event).then_some(Request::Settled),
            // An error may have lost events: read again to be sure.
            Err(_) => Some(Request::Settled),
        };
        if let Some(request) = request {
            let _ = requests.unbounded_send(request);
        }
        // Recorded after the request is queued, so a test that sees the path knows it is.
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(event) = &event {
            delivered
                .lock()
                .unwrap()
                .extend(event.paths.iter().cloned());
        }
    })?;
    let parent_result = watched_parent
        .as_deref()
        .map(|parent| watcher.watch(parent, notify::RecursiveMode::NonRecursive));
    let parent_ok = matches!(parent_result, Some(Ok(())));
    if !parent_ok {
        has_parent_watch.store(false, Ordering::Release);
    }
    let root_result = watcher.watch(&root, notify::RecursiveMode::NonRecursive);
    if !parent_ok {
        root_result?;
    }
    Ok(watcher)
}

/// Whether `current/` itself was created, removed, or atomically replaced inside its parent
/// `omarchy/` directory (for example via a symlink swap or late creation).
fn root_replaced(root: &Path, event: &notify::Event) -> bool {
    matches!(
        event.kind,
        notify::EventKind::Create(_)
            | notify::EventKind::Remove(_)
            | notify::EventKind::Modify(notify::event::ModifyKind::Name(_))
    ) && event.paths.iter().any(|path| path == root)
}

/// Whether `current/` itself was removed or moved away: inotify then reports the watched
/// directory's own path, and a `current/`-only watch sees nothing of its replacement.
fn lost(root: &Path, event: &notify::Event) -> bool {
    matches!(
        event.kind,
        notify::EventKind::Remove(_)
            | notify::EventKind::Modify(notify::event::ModifyKind::Name(_))
    ) && event.paths.iter().any(|path| path == root)
}

/// Whether an event in `current/` can change the theme: one on `theme/`, which a switch
/// replaces, or on `theme.name`, which it writes last. `background`, the staging `next-theme`
/// and reads cannot.
fn settles(root: &Path, event: &notify::Event) -> bool {
    if matches!(event.kind, notify::EventKind::Access(_)) {
        return false;
    }
    event.need_rescan()
        || event.paths.iter().any(|path| {
            path.parent() == Some(root)
                && path
                    .file_name()
                    .is_some_and(|name| name == THEME_DIRECTORY || name == NAME_FILE)
        })
}

/// The Omarchy theme's palette for a resolved Omarchy selection, once a read has found one;
/// any other selection unchanged.
pub fn resolve(resolved: ResolvedTheme, cx: &App) -> ResolvedTheme {
    if resolved.selection != ThemeSelection::Omarchy {
        return resolved;
    }
    match cx
        .try_global::<Omarchy>()
        .and_then(|state| state.shown.last_good.as_ref())
    {
        Some((mapped, _)) => ResolvedTheme {
            palette: mapped.palette,
            is_light: mapped.is_light,
            ..resolved
        },
        None => resolved,
    }
}

/// What the Settings picker shows for the Omarchy theme.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// `colors.toml` is a regular file: the card is offered even when not selected.
    pub offered: bool,
    /// The palette its miniature draws: the one the theme applies.
    pub palette: Palette,
    /// The short caption: "Follows Tokyo Night", or "Keeping Tokyo Night" while unavailable.
    pub description: String,
    /// The theme cannot be read: the card's name line says "Unavailable".
    pub unavailable: bool,
    /// The whole state with its reason, for the tooltip.
    pub status: String,
    /// "Omarchy theme", and while unavailable its state as well: "Omarchy theme,
    /// unavailable: colors.toml is missing. Keeping Tokyo Night."
    pub accessible_name: String,
    /// Why the theme cannot be read, as a sentence, while it cannot.
    pub reason: Option<String>,
    pub revision: u64,
    pub arrived: Option<Instant>,
}

/// Test-only: every description the card can show, for a theme named `name`: reading,
/// following it or an unnamed theme, and, unavailable, using the default, keeping it or
/// keeping unnamed colors.
#[cfg(any(test, feature = "test-support"))]
pub fn every_description(name: &str) -> Vec<String> {
    let kept = |name: Option<&str>| {
        let palette = super::ThemeChoice::default().palette();
        let mapped = Mapped {
            palette,
            is_light: palette.is_light(),
        };
        Some((mapped, name.map(str::to_owned)))
    };
    let problem = Some("colors.toml is missing".to_owned());
    [
        Shown {
            pending: true,
            ..Shown::default()
        },
        Shown {
            name: Some(name.to_owned()),
            ..Shown::default()
        },
        Shown::default(),
        Shown {
            problem: problem.clone(),
            ..Shown::default()
        },
        Shown {
            problem: problem.clone(),
            last_good: kept(Some(name)),
            ..Shown::default()
        },
        Shown {
            problem,
            last_good: kept(None),
            ..Shown::default()
        },
    ]
    .iter()
    .map(Shown::description)
    .collect()
}

/// The card, or `None` when nothing is read on this desktop.
pub fn card(cx: &App) -> Option<Card> {
    let state = cx.try_global::<Omarchy>()?;
    let shown = &state.shown;
    Some(Card {
        offered: shown.available,
        palette: shown.last_good.as_ref().map_or_else(
            || super::ThemeChoice::default().palette(),
            |(mapped, _)| mapped.palette,
        ),
        description: shown.description(),
        unavailable: shown.fallback().is_some(),
        status: shown.status(),
        accessible_name: match (&shown.problem, shown.fallback()) {
            (Some(problem), Some(kept)) => {
                format!("Omarchy theme, unavailable: {problem}. {kept}.")
            }
            _ => "Omarchy theme".into(),
        },
        reason: shown
            .fallback()
            .and(shown.problem.as_ref())
            .map(|problem| format!("{problem}.")),
        revision: state.revision,
        arrived: state.arrived,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, TestAppContext};

    const TOKYO_NIGHT: &[u8] =
        include_bytes!("../../../app/tests/fixtures/omarchy/tokyo-night.toml");
    const WHITE: &[u8] = include_bytes!("../../../app/tests/fixtures/omarchy/white.toml");
    const LATTE: &[u8] =
        include_bytes!("../../../app/tests/fixtures/omarchy/catppuccin-latte.toml");

    fn mapped(bytes: &[u8]) -> Mapped {
        palette::map(&palette::parse(bytes, false).unwrap())
    }

    fn current(parent: &Path, colors: &[u8], name: &str) -> PathBuf {
        let root = parent.join("current");
        std::fs::create_dir_all(root.join(THEME_DIRECTORY).join("backgrounds")).unwrap();
        std::fs::write(root.join(THEME_DIRECTORY).join(COLORS_FILE), colors).unwrap();
        std::fs::write(root.join(NAME_FILE), format!("{name}\n")).unwrap();
        std::os::unix::fs::symlink(
            root.join(THEME_DIRECTORY).join("backgrounds"),
            root.join("background"),
        )
        .unwrap();
        root
    }

    #[test]
    fn theme_names_are_title_cased_and_bounded() {
        assert_eq!(
            display_name("tokyo-night\n").as_deref(),
            Some("Tokyo Night")
        );
        assert_eq!(
            display_name("catppuccin-latte").as_deref(),
            Some("Catppuccin Latte")
        );
        assert_eq!(display_name("  retro-82 ").as_deref(), Some("Retro 82"));
        assert_eq!(display_name("rosé_pine").as_deref(), Some("Rosé Pine"));
        for unusable in ["", "  \n", "tokyo\nnight", "tokyo\u{7}night", "-_-"] {
            assert_eq!(display_name(unusable), None, "{unusable:?}");
        }
        let long = display_name(&"a".repeat(200)).unwrap();
        assert_eq!(long.len(), MAX_NAME_BYTES);
        // Bounded on a character boundary.
        let accented = display_name(&"é".repeat(40)).unwrap();
        assert!(accented.len() <= MAX_NAME_BYTES && accented.starts_with('É'));
    }

    #[test]
    fn a_failed_read_keeps_the_last_good_palette_and_says_why() {
        let pending = Shown {
            pending: true,
            ..Shown::default()
        };
        let texts = |shown: &Shown| {
            let reason = shown
                .fallback()
                .and(shown.problem.clone())
                .map(|problem| format!("{problem}."));
            (shown.description(), shown.status(), reason)
        };
        let reading = "Reading your theme…".to_owned();
        assert_eq!(texts(&pending), (reading.clone(), reading, None));
        let problem = || Reading {
            available: true,
            name: Some("Broken".into()),
            outcome: Err(
                "colors.toml is missing a background color (background, bg or color0)".into(),
            ),
        };
        let reason = Some("colors.toml is missing a background color (background, bg or color0).");
        let first = pending.after(problem());
        assert_eq!(first.last_good, None);
        assert_eq!(
            texts(&first),
            (
                "Using Midnight".into(),
                "Unavailable: colors.toml is missing a background color \
                 (background, bg or color0). Using Midnight."
                    .into(),
                reason.map(Into::into),
            )
        );
        let good = first.after(Reading {
            available: true,
            name: Some("Tokyo Night".into()),
            outcome: Ok(mapped(TOKYO_NIGHT)),
        });
        let follows = "Follows Tokyo Night".to_owned();
        assert_eq!(texts(&good), (follows.clone(), follows, None));
        let broken = good.after(problem());
        assert_eq!(
            broken.last_good,
            Some((mapped(TOKYO_NIGHT), Some("Tokyo Night".into())))
        );
        assert_eq!(
            texts(&broken),
            (
                "Keeping Tokyo Night".into(),
                "Unavailable: colors.toml is missing a background color \
                 (background, bg or color0). Keeping Tokyo Night."
                    .into(),
                reason.map(Into::into),
            )
        );
        let unnamed = Shown::default()
            .after(Reading {
                available: true,
                name: None,
                outcome: Ok(mapped(TOKYO_NIGHT)),
            })
            .after(problem());
        assert_eq!(unnamed.description(), "Keeping the last colors");
    }

    #[gpui_kit::test]
    fn a_stale_reread_never_replaces_a_newer_one(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let root = current(fixture.path(), TOKYO_NIGHT, "tokyo-night");
        cx.update(|cx| drop(install(Some(root), cx)));
        cx.run_until_parked();
        let revision = || cx.read(|cx| card(cx).unwrap().revision);
        assert_eq!(revision(), 1, "the first read finished");
        let reading = |bytes: &[u8], name: &str| Reading {
            available: true,
            name: Some(name.into()),
            outcome: Ok(mapped(bytes)),
        };

        let (older, _, _) = cx.update(begin).unwrap();
        let (newer, _, _) = cx.update(begin).unwrap();
        cx.update(|cx| finish(newer, reading(WHITE, "White"), cx));
        cx.update(|cx| finish(older, reading(LATTE, "Catppuccin Latte"), cx));
        let shown = cx.read(|cx| card(cx).unwrap());
        assert_eq!(shown.palette, mapped(WHITE).palette);
        assert_eq!(shown.description, "Follows White");
        assert_eq!(shown.revision, 2);

        cx.update(|cx| finish(newer, reading(WHITE, "White"), cx));
        assert_eq!(revision(), 2, "the same theme again changes nothing");
    }

    #[gpui_kit::test]
    fn launch_waits_only_for_a_selected_theme(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let root = current(fixture.path(), TOKYO_NIGHT, "tokyo-night");
        let unselected = cx.update(|cx| start_at(Some(root.clone()), false, cx));
        assert!(unselected.0.is_none());
        cx.run_until_parked();
        assert!(cx.read(|cx| card(cx).unwrap().offered));
        let selected = cx.update(|cx| start_at(Some(root), true, cx));
        assert!(selected.0.is_some());
    }
}
