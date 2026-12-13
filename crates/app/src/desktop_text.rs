//! Desktop text preferences and bundled font registration re-exported from
//! `gitturtle_ui`.

pub use gitturtle_ui::desktop_text::*;

#[cfg(all(test, target_os = "linux"))]
pub(super) fn run_code_font_lookup(
    program: Box<dyn Fn() -> std::process::Command + Send>,
    cx: &mut gpui_kit::App,
) -> gpui_kit::Task<()> {
    let text = gpui_kit::TextSystem::new(std::sync::Arc::new(
        gpui_wgpu::CosmicTextSystem::new_without_system_fonts("IBM Plex Sans"),
    ));
    text.add_fonts(code_font_faces()).unwrap();
    run_code_font_lookup_with_text(program, std::sync::Arc::new(text), cx)
}

#[cfg(all(test, target_os = "linux"))]
pub(crate) fn interface_text() -> std::sync::Arc<gpui_kit::TextSystem> {
    let text = gpui_kit::TextSystem::new(std::sync::Arc::new(
        gpui_wgpu::CosmicTextSystem::new_without_system_fonts("IBM Plex Sans"),
    ));
    text.add_fonts(interface_font_faces()).unwrap();
    std::sync::Arc::new(text)
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn pass_real_time(executor: &gpui_kit::BackgroundExecutor) {
    std::thread::sleep(READ_POLL);
    executor.advance_clock(READ_POLL);
    executor.run_until_parked();
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn pass_real_time_only(executor: &gpui_kit::BackgroundExecutor) {
    std::thread::sleep(READ_POLL);
    executor.run_until_parked();
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn exited_unreaped(pid: libc::pid_t) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(')')
            .is_some_and(|(_, fields)| fields.trim_start().starts_with('Z'))
    })
}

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

    pub(super) fn answer(&self, family: &str) {
        let staged = self.0.path().join("family.staged");
        std::fs::write(&staged, family).unwrap();
        std::fs::rename(staged, self.0.path().join("family")).unwrap();
    }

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

    pub(super) fn code_font_queries(&self) -> usize {
        self.queries()
            .iter()
            .filter(|(_, pattern)| pattern == "monospace")
            .count()
    }

    pub(super) fn overlapped(&self) -> bool {
        self.0.path().join("overlap").exists()
    }

    pub(super) fn exited(&self, count: usize) -> bool {
        self.queries()
            .get(count - 1)
            .is_some_and(|(pid, _)| exited_unreaped(*pid) || reaped(*pid))
    }

    pub(super) fn reaped(&self) -> bool {
        self.queries().iter().all(|(pid, _)| reaped(*pid))
    }
}

#[cfg(test)]
#[path = "desktop_text_tests.rs"]
mod app_tests;
