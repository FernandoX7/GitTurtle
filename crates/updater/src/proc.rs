//! Shared bounded Unix subprocess execution with `process_group(0)` teardown.

#![cfg(unix)]

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process_group};

use crate::error::UpdaterError;

const POLL_INTERVAL: Duration = Duration::from_millis(10);
const READ_CHUNK_BYTES: usize = 4_096;

pub(crate) struct BoundedOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
}

/// Kills the child's entire process group (when known) and reaps the child process.
pub(crate) fn kill_group_and_reap(pgid: Option<Pid>, child: &mut Child) {
    if let Some(pid) = pgid {
        let _ = kill_process_group(pid, Signal::KILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Converts a `Child::id()` into a `rustix::process::Pid`.
pub(crate) fn child_pgid(child: &Child) -> Option<Pid> {
    i32::try_from(child.id()).ok().and_then(Pid::from_raw)
}

/// Runs `cmd` in its own process group (`process_group(0)`) with `stdin(null)`,
/// enforcing a hard combined `stdout + stderr` byte cap, deadline, and cancellation flag.
///
/// Stderr bytes are counted against `max_combined_bytes` and discarded so untrusted
/// child diagnostics are never exposed or logged.
pub(crate) fn run_bounded_command(
    cmd: &mut Command,
    max_combined_bytes: usize,
    timeout: Duration,
    cancel: &AtomicBool,
    timeout_label: &'static str,
    cap_label: &'static str,
) -> Result<BoundedOutput, UpdaterError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(UpdaterError::Cancelled);
    }

    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);

    let mut child = cmd
        .spawn()
        .map_err(|_| UpdaterError::Io("failed to spawn helper process"))?;
    let pgid = child_pgid(&child);
    let stdout_pipe = child
        .stdout
        .take()
        .ok_or(UpdaterError::Io("helper process stdout pipe unavailable"))?;
    let stderr_pipe = child
        .stderr
        .take()
        .ok_or(UpdaterError::Io("helper process stderr pipe unavailable"))?;

    let total_bytes = Arc::new(AtomicUsize::new(0));
    let overflowed = Arc::new(AtomicBool::new(false));

    let out_total = Arc::clone(&total_bytes);
    let out_overflow = Arc::clone(&overflowed);
    let out_handle = thread::spawn(move || {
        read_pipe_capped(
            stdout_pipe,
            max_combined_bytes,
            true,
            &out_total,
            &out_overflow,
        )
    });

    let err_total = Arc::clone(&total_bytes);
    let err_overflow = Arc::clone(&overflowed);
    let err_handle = thread::spawn(move || {
        let _ = read_pipe_capped(
            stderr_pipe,
            max_combined_bytes,
            false,
            &err_total,
            &err_overflow,
        );
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            kill_group_and_reap(pgid, &mut child);
            let _ = out_handle.join();
            let _ = err_handle.join();
            return Err(UpdaterError::Cancelled);
        }
        if overflowed.load(Ordering::Relaxed) {
            kill_group_and_reap(pgid, &mut child);
            let _ = out_handle.join();
            let _ = err_handle.join();
            return Err(UpdaterError::SizeCapExceeded(cap_label));
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    kill_group_and_reap(pgid, &mut child);
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err(UpdaterError::Timeout(timeout_label));
                }
                thread::sleep(POLL_INTERVAL);
            }
            Err(_) => {
                kill_group_and_reap(pgid, &mut child);
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(UpdaterError::Io("failed while waiting on helper process"));
            }
        }
    };

    // Terminate any lingering descendant in the process group that may keep pipes open.
    if let Some(pid) = pgid {
        let _ = kill_process_group(pid, Signal::KILL);
    }

    let stdout = out_handle
        .join()
        .map_err(|_| UpdaterError::Io("stdout reader thread panicked"))??;
    let _ = err_handle.join();

    if overflowed.load(Ordering::Relaxed) || stdout.len() > max_combined_bytes {
        return Err(UpdaterError::SizeCapExceeded(cap_label));
    }

    Ok(BoundedOutput { status, stdout })
}

fn read_pipe_capped<R: Read>(
    mut reader: R,
    max_combined_bytes: usize,
    keep_bytes: bool,
    total_bytes: &AtomicUsize,
    overflowed: &AtomicBool,
) -> Result<Vec<u8>, UpdaterError> {
    let mut kept = Vec::new();
    let mut buf = [0u8; READ_CHUNK_BYTES];
    loop {
        if overflowed.load(Ordering::Relaxed) {
            break;
        }
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let prev = total_bytes.fetch_add(n, Ordering::Relaxed);
                let new_total = prev.saturating_add(n);
                if new_total > max_combined_bytes {
                    overflowed.store(true, Ordering::Relaxed);
                    break;
                }
                if keep_bytes {
                    kept.extend_from_slice(&buf[..n]);
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(UpdaterError::Io("failed reading helper process pipe")),
        }
    }
    Ok(kept)
}
