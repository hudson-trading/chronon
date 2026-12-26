//! Linux ptrace detach convergence.

use super::ptrace_wait::{
    detach_idle_backoff, detach_timeout_for_thread_count, DETACH_WAIT_TIMEOUT,
};
use super::*;

impl ProcessController {
    /// Update tracking after one ptrace detach attempt.
    ///
    /// ESRCH is final when a terminal wait, ECHILD, or a delayed-zombie
    /// leader confirms that this thread cannot be detached.
    fn handle_detach_result(&mut self, tid: i32, result: nix::Result<()>) -> bool {
        match result {
            Ok(()) | Err(nix::errno::Errno::ECHILD) => {
                self.threads.remove(&tid);
                true
            }
            Err(nix::errno::Errno::ESRCH) => {
                if self.reap_detach_race(tid)
                    || (tid == self.pid && thread_is_zombie(self.pid, tid))
                {
                    self.threads.remove(&tid);
                    true
                } else {
                    debug!(
                        target: "chronon::ptrace::detach",
                        tid,
                        "detach reported ESRCH without a terminal wait status; keeping it tracked"
                    );
                    false
                }
            }
            Err(e) => {
                debug!(target: "chronon::ptrace::detach", tid, "failed to detach thread: {}", e);
                false
            }
        }
    }

    /// Detach one tracked thread and report whether tracking changed.
    pub(super) fn detach_single_thread(&mut self, tid: i32) -> bool {
        let signal = match self.threads.get(&tid) {
            Some(ThreadState::Stopped { reason, .. }) => reason.delivery_signal(),
            _ => 0,
        };
        self.detach_with_signal(tid, signal)
    }

    /// Pass the kernel signal number through unchanged, including real-time signals.
    fn detach_with_signal(&mut self, tid: i32, signal: i32) -> bool {
        #[cfg(test)]
        if let Some(errno) = self.test_detach_errno.remove(&tid) {
            return self.handle_detach_result(tid, Err(errno));
        }

        let result = ptrace_restart(Pid::from_raw(tid), Restart::Detach(signal));
        self.handle_detach_result(tid, result)
    }

    /// Python's Popen.wait() can consume a stop while we still record Running.
    /// Recover the pending signal with GETSIGINFO before detaching.
    fn detach_unobserved_stop(&mut self, tid: i32) -> Result<bool> {
        if !matches!(
            self.threads.get(&tid),
            Some(ThreadState::Running { .. } | ThreadState::PendingStop { .. })
        ) {
            return Ok(false);
        }

        let signal = match self.getsiginfo_observed_tid(tid) {
            // Ptrace events have their event number in the high byte of si_code.
            // They and group-stops do not have a signal to redeliver.
            Ok(info) if info.si_code >> 8 > 0 => 0,
            Ok(info) => info.si_signo,
            Err(nix::errno::Errno::EINVAL) => 0,
            Err(nix::errno::Errno::ESRCH) => return Ok(false),
            Err(error) => {
                return Err(ptrace_error(
                    format!("read stop info for thread {tid}"),
                    error,
                ))
            }
        };
        Ok(self.detach_with_signal(tid, signal))
    }

    /// Drain events, request missing stops, and detach threads that are stopped.
    fn detach_pass(&mut self, pending_stop_deadline: Instant) -> Result<bool> {
        let before_drain = self.threads.len();
        let mut first_error = self.drain_events_internal().err();
        let mut made_progress = self.threads.len() != before_drain;

        // A worker can exec into the leader's TID. Keep the leader traced
        // until every worker has detached so the new image remains reachable.
        let tids: Vec<i32> = self.threads.keys().rev().copied().collect();
        for tid in tids {
            if tid == self.pid && self.threads.len() > 1 {
                continue;
            }
            match self.detach_unobserved_stop(tid) {
                Ok(detached) => made_progress |= detached,
                Err(error) => {
                    first_error.get_or_insert(error);
                    continue;
                }
            }
            let Some(state) = self.threads.get(&tid).copied() else {
                continue;
            };

            match state {
                ThreadState::Running { .. } => match self.request_stop_if_running(tid) {
                    Ok(_) | Err(Error::ThreadNotFound { .. }) => {
                        // The stop can finish before this thread gets CPU time again.
                        self.detach_unobserved_stop(tid)?;
                        made_progress = true;
                    }
                    Err(e) => {
                        debug!(
                            target: "chronon::ptrace::detach",
                            tid,
                            error = %e,
                            "failed to request stop during detach"
                        );
                    }
                },
                ThreadState::PendingStop { generation } => {
                    let remaining = pending_stop_deadline.saturating_duration_since(Instant::now());
                    let per_thread_timeout = remaining.min(DETACH_WAIT_TIMEOUT);
                    if per_thread_timeout.is_zero() {
                        continue;
                    }
                    match self.wait_for_owned_stop_configured(tid, generation, per_thread_timeout) {
                        Ok(DeferredThreadStop::Stopped(_)) => {
                            made_progress |= self.detach_single_thread(tid);
                        }
                        Err(Error::ThreadNotFound { .. }) => made_progress = true,
                        Ok(DeferredThreadStop::Pending(_)) => {
                            // Timeout: thread stays PendingStop, will retry next iteration.
                        }
                        Err(e) => {
                            debug!(
                                target: "chronon::ptrace::detach",
                                tid,
                                error = %e,
                                "failed while waiting for pending stop during detach"
                            );
                        }
                    }
                }
                ThreadState::Stopped { .. } => made_progress |= self.detach_single_thread(tid),
            }
        }

        // A wait decoding error can be recovered by GETSIGINFO and detach in
        // this same pass. Report success if cleanup finished despite that error.
        if self.threads.is_empty() {
            return Ok(true);
        }
        first_error.map_or(Ok(made_progress), Err)
    }

    /// Drive every tracked thread to a detached or terminal state.
    pub(super) fn detach_all(&mut self) -> Result<()> {
        self.next_thread_discovery = None;
        if self.threads.is_empty() {
            return Ok(());
        }

        let deadline = Instant::now() + detach_timeout_for_thread_count(self.threads.len());
        let mut idle_iterations: u32 = 0;

        loop {
            let made_progress = self.detach_pass(deadline)?;

            if self.threads.is_empty() {
                return Ok(());
            }

            if Instant::now() >= deadline {
                self.detach_pass(Instant::now())?;
                if self.threads.is_empty() {
                    return Ok(());
                }
                return Err(Error::OperationTimedOut {
                    operation: "detach threads",
                    target: format!(
                        "pid {} with {} thread(s) remaining",
                        self.pid,
                        self.threads.len()
                    ),
                });
            }

            detach_idle_backoff(&mut idle_iterations, made_progress);
        }
    }

    /// Keep ownership until every accepted stop is detached or the tracee exits.
    pub(super) fn detach_all_on_drop(&mut self) {
        self.next_thread_discovery = None;
        if self.threads.is_empty() {
            return;
        }

        let mut idle_iterations: u32 = 0;
        while !self.threads.is_empty() {
            // Skip timed waits so delayed stops reach the idle backoff.
            let made_progress = match self.detach_pass(Instant::now()) {
                Ok(made_progress) => made_progress,
                Err(error) => {
                    debug!(
                        target: "chronon::ptrace::detach",
                        pid = self.pid,
                        error = %error,
                        "ptrace cleanup attempt failed"
                    );
                    false
                }
            };
            detach_idle_backoff(&mut idle_iterations, made_progress);
        }
    }

    /// Consume a terminal status that raced with `PTRACE_DETACH`.
    fn reap_detach_race(&mut self, tid: i32) -> bool {
        match self.waitpid_observed_tid(tid, Some(WaitPidFlag::__WALL | WaitPidFlag::WNOHANG)) {
            Ok(WaitStatus::Terminal(pid, exit)) => {
                self.record_root_process_exit(pid.as_raw(), exit);
                true
            }
            Err(nix::errno::Errno::ECHILD) => true,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct OwnedChild(std::process::Child);

    impl Drop for OwnedChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn pending_stop_timeout_is_not_detach_progress() {
        let child = OwnedChild(
            std::process::Command::new("/bin/sleep")
                .arg("30")
                .spawn()
                .expect("spawn owned child"),
        );
        let tid = i32::try_from(child.0.id()).unwrap();
        let mut controller = ProcessController::new(tid);
        controller
            .threads
            .insert(tid, ThreadState::PendingStop { generation: 7 });

        let deadline = Instant::now() + Duration::from_secs(5);
        let result = controller.detach_pass(deadline);
        let completed_before_deadline = Instant::now() < deadline;
        let still_pending = matches!(
            controller.threads.get(&tid),
            Some(ThreadState::PendingStop { generation: 7 })
        );

        controller.threads.clear();
        drop(child);

        assert!(
            completed_before_deadline,
            "detach must exercise the pending-stop wait before its deadline"
        );
        assert!(still_pending, "timed-out child must remain pending");
        assert!(!result.unwrap(), "a pending stop timeout is not progress");
    }
}
