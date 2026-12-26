//! Reaping of previously ptraced processes.
//! Reaping of processes that remain waitable after ptrace cleanup.

use std::time::{Duration, Instant};

use nix::sys::signal::Signal;
use nix::sys::wait::WaitPidFlag;
use nix::unistd::Pid;

use super::ptrace_wait::{ptrace_error, ptrace_restart, waitpid_tid_only, Restart, WaitStatus};
use super::PTRACE_EVENT_STOP;
use crate::{Error, Result};

/// Poll interval for reaping a whole process via `reap_process`.
/// Longer than the per-thread interval since this runs on a teardown path
/// where latency is less critical.
const PROCESS_REAP_POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Result of an exact-TID `__WALL` wait for a traced process.
pub enum ReapProcessOutcome {
    /// The process returned a terminal wait status.
    Reaped,
    /// No terminal status arrived before the deadline.
    TimedOut,
}

fn detach_reaped_stop(pid: Pid, signal: i32) -> Result<()> {
    match ptrace_restart(pid, Restart::Detach(signal)) {
        Ok(()) | Err(nix::errno::Errno::ESRCH) | Err(nix::errno::Errno::ECHILD) => Ok(()),
        Err(error) => Err(ptrace_error(
            format!("detach stopped process {pid} while reaping"),
            error,
        )),
    }
}

/// Wait up to `timeout` for the traced process to reach a terminal state.
///
/// Exact-TID `__WALL` waits avoid consuming events for other controllers in
/// the same tracer process.
pub fn reap_process(pid: i32, timeout: Duration) -> Result<ReapProcessOutcome> {
    let pid = Pid::from_raw(pid);
    let deadline = Instant::now() + timeout;
    loop {
        match waitpid_tid_only(pid, Some(WaitPidFlag::WNOHANG | WaitPidFlag::__WALL)) {
            Err(nix::errno::Errno::ECHILD) => return Ok(ReapProcessOutcome::Reaped),
            Ok(WaitStatus::StillAlive) if Instant::now() >= deadline => {
                return Ok(ReapProcessOutcome::TimedOut);
            }
            Ok(WaitStatus::StillAlive) => std::thread::sleep(PROCESS_REAP_POLL_INTERVAL),
            Err(nix::errno::Errno::EINTR) => {}
            Ok(WaitStatus::Terminal(..)) => {
                return Ok(ReapProcessOutcome::Reaped);
            }
            Ok(WaitStatus::Stopped(_, signal)) => detach_reaped_stop(pid, signal)?,
            Ok(WaitStatus::PtraceEvent(_, signal, event)) => {
                let signal = if event == PTRACE_EVENT_STOP && signal != Signal::SIGTRAP {
                    signal as i32
                } else {
                    0
                };
                detach_reaped_stop(pid, signal)?;
            }
            Ok(WaitStatus::Other(status)) => {
                return Err(Error::InvalidData(format!(
                    "unexpected wait status while reaping process {pid}: {status:?}"
                )));
            }
            Err(error) => {
                return Err(ptrace_error(format!("reap process {pid}"), error));
            }
        }
    }
}
