//! Shared Linux ptrace wait and detach rules.

use crate::{Error, ProcessExit};
use chronon_process::state::{is_terminal_linux_state, proc_stat_state};
use nix::errno::Errno;
use nix::libc;
use nix::sys::signal::Signal;
use nix::sys::wait::{WaitPidFlag, WaitStatus as NixWaitStatus};
use nix::unistd::Pid;
use std::time::Duration;

pub(super) const DETACH_WAIT_TIMEOUT: Duration = Duration::from_millis(250);
const DETACH_TOTAL_TIMEOUT_CAP: Duration = Duration::from_secs(10);
const DETACH_YIELD_BEFORE_SLEEP: u32 = 16;

/// Scale the detach deadline by thread count, up to the global cap.
pub(super) fn detach_timeout_for_thread_count(thread_count: usize) -> Duration {
    let thread_count = u32::try_from(thread_count).unwrap_or(u32::MAX);
    DETACH_WAIT_TIMEOUT
        .checked_mul(thread_count.max(1))
        .unwrap_or(DETACH_TOTAL_TIMEOUT_CAP)
        .min(DETACH_TOTAL_TIMEOUT_CAP)
}

/// A group leader can remain a zombie while its other threads run. It cannot
/// accept another ptrace stop or detach request in that state.
pub(super) fn thread_is_zombie(pid: i32, tid: i32) -> bool {
    std::fs::read(format!("/proc/{pid}/task/{tid}/stat"))
        .ok()
        .and_then(|stat| proc_stat_state(&stat))
        == Some(b'Z')
}

/// Return true when procfs shows a terminal thread state or no thread entry.
pub(super) fn thread_is_terminal(pid: i32, tid: i32) -> bool {
    match std::fs::read(format!("/proc/{pid}/task/{tid}/stat")) {
        Ok(stat) => proc_stat_state(&stat).is_some_and(is_terminal_linux_state),
        Err(error) => matches!(error.raw_os_error(), Some(libc::ENOENT | libc::ESRCH)),
    }
}

/// Map a `/proc/<pid>/task` read failure to a target-aware error.
pub(super) fn map_proc_task_read_error(pid: i32, path: &str, err: std::io::Error) -> Error {
    match err.kind() {
        std::io::ErrorKind::NotFound => chronon_process::Error::ProcessNotFound { pid }.into(),
        std::io::ErrorKind::PermissionDenied => chronon_process::Error::PermissionDenied {
            cause: chronon_process::PermissionDeniedCause::Denied,
            detail: format!("cannot read {path}: {err}"),
        }
        .into(),
        _ => chronon_process::Error::Io(err)
            .with_context(format!("cannot read {path}"))
            .into(),
    }
}

/// Attach an operation label to a ptrace errno.
pub(super) fn ptrace_error(operation: impl Into<String>, error: nix::errno::Errno) -> Error {
    chronon_process::Error::Io(std::io::Error::from_raw_os_error(error as i32))
        .with_context(operation)
        .into()
}

/// CONT and DETACH take a kernel signal number, or zero for no signal.
pub(super) enum Restart {
    Continue(i32),
    Detach(i32),
    Listen,
}

pub(super) fn ptrace_restart(pid: Pid, restart: Restart) -> nix::Result<()> {
    let (request, signal) = match restart {
        Restart::Continue(signal) => (libc::PTRACE_CONT, signal),
        Restart::Detach(signal) => (libc::PTRACE_DETACH, signal),
        Restart::Listen => (libc::PTRACE_LISTEN, 0),
    };
    // SAFETY: These requests ignore the address and take a signal number
    // or zero as data. LISTEN ignores data too.
    let result = unsafe {
        libc::ptrace(
            request,
            pid.as_raw(),
            std::ptr::null_mut::<libc::c_void>(),
            signal as usize as *mut libc::c_void,
        )
    };
    Errno::result(result).map(|_| ())
}

/// Linux can report signals that do not fit in nix's Signal enum.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum WaitStatus {
    StillAlive,
    Stopped(Pid, i32),
    PtraceEvent(Pid, Signal, i32),
    Terminal(Pid, ProcessExit),
    Other(NixWaitStatus),
}

impl WaitStatus {
    fn from_raw(pid: Pid, status: i32) -> nix::Result<Self> {
        match NixWaitStatus::from_raw(pid, status) {
            Ok(NixWaitStatus::Stopped(_, signal)) => Ok(Self::Stopped(pid, signal as i32)),
            Ok(NixWaitStatus::PtraceEvent(_, signal, event)) => {
                Ok(Self::PtraceEvent(pid, signal, event))
            }
            Ok(NixWaitStatus::Exited(_, code)) => {
                Ok(Self::Terminal(pid, ProcessExit::Exited(code)))
            }
            Ok(NixWaitStatus::Signaled(_, signal, _)) => {
                Ok(Self::Terminal(pid, ProcessExit::Signaled(signal as i32)))
            }
            Ok(other) => Ok(Self::Other(other)),
            // nix has already handled syscall stops. Only ordinary stops
            // have no ptrace event in the upper half of the status word.
            Err(Errno::EINVAL) if libc::WIFSTOPPED(status) && status >> 16 == 0 => {
                Ok(Self::Stopped(pid, libc::WSTOPSIG(status)))
            }
            Err(Errno::EINVAL) if libc::WIFSIGNALED(status) => Ok(Self::Terminal(
                pid,
                ProcessExit::Signaled(libc::WTERMSIG(status)),
            )),
            Err(error) => Err(error),
        }
    }
}

/// Wait for one exact TID, so an event from another tracee cannot be consumed.
pub(super) fn waitpid_tid_only(tid: Pid, flags: Option<WaitPidFlag>) -> nix::Result<WaitStatus> {
    debug_assert!(
        tid.as_raw() > 0,
        "waitpid_tid_only called with non-positive tid: {tid}"
    );
    // A successful wait consumes the notification. Keep the raw status so
    // we can still deliver signals such as glibc's SIGSETXID (33).
    let mut status = 0;
    let options = flags.map_or(0, |flags| flags.bits());
    // SAFETY: status is writable for the duration of the call.
    let waited = unsafe { libc::waitpid(tid.as_raw(), &mut status, options) };
    match Errno::result(waited)? {
        0 => Ok(WaitStatus::StillAlive),
        pid => WaitStatus::from_raw(Pid::from_raw(pid), status),
    }
}

/// Yield on short stalls, then sleep if detach stops making progress.
pub(super) fn detach_idle_backoff(idle_iterations: &mut u32, made_progress: bool) {
    if made_progress {
        *idle_iterations = 0;
    } else {
        *idle_iterations = idle_iterations.saturating_add(1);
        if *idle_iterations > DETACH_YIELD_BEFORE_SLEEP {
            std::thread::sleep(Duration::from_millis(1));
        } else {
            std::thread::yield_now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_kernel_signals_in_delivery_and_exit_statuses() {
        let pid = Pid::from_raw(123);
        for signal in [32, 33, libc::SIGRTMIN(), libc::SIGRTMAX()] {
            assert_eq!(
                WaitStatus::from_raw(pid, (signal << 8) | 0x7f),
                Ok(WaitStatus::Stopped(pid, signal))
            );
            assert_eq!(
                WaitStatus::from_raw(pid, signal),
                Ok(WaitStatus::Terminal(pid, ProcessExit::Signaled(signal)))
            );
        }
    }

    #[test]
    fn syscall_and_event_stops_are_not_signal_deliveries() {
        let pid = Pid::from_raw(123);
        let syscall = ((libc::SIGTRAP | 0x80) << 8) | 0x7f;
        assert_eq!(
            WaitStatus::from_raw(pid, syscall),
            Ok(WaitStatus::Other(NixWaitStatus::PtraceSyscall(pid)))
        );
        let event = (libc::PTRACE_EVENT_EXEC << 16) | (33 << 8) | 0x7f;
        assert_eq!(WaitStatus::from_raw(pid, event), Err(Errno::EINVAL));
    }
}
