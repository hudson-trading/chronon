//! Thread-sampling orchestration.

mod capture;
mod native;
mod native_only;

use chronon_process::capture::ThreadCapture;
use chronon_process::Process;
use chronon_python_engine::LinkedListWalkError;

use crate::python::stack::prefetch::ThreadStateSnapshot;
use crate::python::stack::threads;
use crate::stats::SampleErrorKind;
use crate::time_phase;
use crate::{Error, Result, ThreadSample};

use super::{
    emit_nonempty_thread_sample, Initialized, RemoteUnwinder, SamplingThreadStop, ThreadSampleEvent,
};

/// How long an on-demand single-thread capture waits for the thread to stop.
#[cfg(target_os = "linux")]
const ON_DEMAND_STOP_WAIT: std::time::Duration = std::time::Duration::from_millis(2);

impl<C: ThreadCapture> RemoteUnwinder<Process, C, Initialized> {
    pub(super) fn unwind_thread_complete(
        &mut self,
        ctx: threads::ThreadSampleContext,
        thread_snapshot: Option<ThreadStateSnapshot>,
        collect_locals: bool,
    ) -> Result<(
        threads::ThreadUnwindResult,
        Option<chronon_native_engine::RawNativeStack>,
    )> {
        if !self.needs_thread_suspension() {
            #[cfg(target_os = "linux")]
            let observation = if self.core.syscall_sampler.is_some() {
                self.get_thread_id_for_tstate(ctx.tstate_addr)?
                    .and_then(|tid| self.observe_syscall(tid))
            } else {
                None
            };
            #[cfg(target_os = "linux")]
            let cpu_state = observation
                .as_ref()
                .map(chronon_process::syscall::SyscallObservation::cpu_state);
            #[cfg(target_os = "linux")]
            let syscall = observation.and_then(|observation| {
                let tid = observation.thread_id();
                self.core
                    .syscall_sampler
                    .as_ref()
                    .map(|sampler| (tid, sampler.finish(observation, None, false)))
            });
            #[cfg(not(target_os = "linux"))]
            let cpu_state = None;
            #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
            let mut result = time_phase!(
                self.core.collect_stats,
                self.core.stats.phase_timing.python_unwind,
                threads::unwind_stack_for_thread(
                    self,
                    ctx,
                    cpu_state,
                    thread_snapshot,
                    collect_locals,
                    false,
                )
            )?;
            #[cfg(target_os = "linux")]
            if let Some((tid, syscall)) = syscall {
                if let Some(thread_info) = &mut result.thread_info {
                    if thread_info.thread_id == tid {
                        thread_info.syscall = Some(syscall);
                    }
                }
            }
            return Ok((result, None));
        }

        #[cfg(target_os = "linux")]
        let cpu_state = (!self.core.profiling_config.capture_syscalls)
            .then(|| self.precompute_cpu_state(ctx.tstate_addr))
            .flatten();
        #[cfg(not(target_os = "linux"))]
        let cpu_state = self.precompute_cpu_state(ctx.tstate_addr);
        let mut state = self.prepare_thread_for_unwind(ctx.tstate_addr)?;
        let stop_state = state.stop.state();
        #[cfg(target_os = "linux")]
        let cpu_state = state
            .syscall
            .as_ref()
            .map(chronon_process::syscall::SyscallObservation::cpu_state)
            .or(cpu_state);
        #[cfg(target_os = "linux")]
        let syscall = self.capture_syscall(&mut state);
        if self.core.profiling_config.blocking
            && !self.is_core_file()
            && matches!(state.stop, SamplingThreadStop::Unavailable)
        {
            return Err(Error::BlockingThreadNotStopped {
                tstate: ctx.tstate_addr.as_usize(),
            });
        }

        let unwind_result = time_phase!(
            self.core.collect_stats,
            self.core.stats.phase_timing.python_unwind,
            threads::unwind_stack_for_thread(
                self,
                ctx,
                cpu_state,
                None,
                collect_locals,
                matches!(stop_state, crate::ThreadStopState::Pending(_)),
            )
        );
        #[cfg(target_os = "macos")]
        self.unwind_native_while_stopped(&mut state);
        let native_state = self.finish_thread_unwind(state)?;
        let mut unwind_result = unwind_result?;
        unwind_result.stop_state = stop_state;

        #[cfg(target_os = "linux")]
        if let Some(thread_info) = &mut unwind_result.thread_info {
            thread_info.syscall = syscall;
        }

        if let (Some(native_state), Some(thread_info)) =
            (native_state, &mut unwind_result.thread_info)
        {
            let Some(native_stack) = self.unwind_native_stack(native_state) else {
                return Ok((unwind_result, None));
            };
            let native_stack = match native_stack {
                Ok(raw_stack)
                    if self
                        .native_unwinder_opt_mut()
                        .is_some_and(|unwinder| unwinder.defers_processing()) =>
                {
                    self.record_native_unwind_outcome(Ok(raw_stack.stop_reason()));
                    return Ok((unwind_result, Some(raw_stack)));
                }
                result => result,
            };
            let python_stack = std::mem::take(&mut thread_info.stack);
            thread_info.stack = self.merge_raw_native_stack(python_stack, native_stack)?;
        }

        Ok((unwind_result, None))
    }

    /// Check if thread suspension is needed for unwinding.
    pub(super) fn needs_thread_suspension(&self) -> bool {
        self.native_enabled() || self.core.profiling_config.blocking
    }

    /// Get statistics collected during unwinding.
    ///
    /// # Errors
    /// Returns an error if statistics collection was not enabled.
    pub fn get_stats(&self) -> Result<&crate::unwinder::config::UnwinderStats> {
        if !self.core.collect_stats {
            return Err(Error::StatisticsCollectionDisabled);
        }

        Ok(&self.core.stats)
    }

    pub(super) fn thread_list_error(&mut self, error: LinkedListWalkError) -> Error {
        let kind = match &error {
            LinkedListWalkError::Cycle { .. } => SampleErrorKind::ThreadListCycle,
            LinkedListWalkError::LimitExceeded { .. } => SampleErrorKind::ThreadListTooMany,
        };
        self.core.record_sample_error(kind);
        Error::InvalidPythonStructure {
            structure: "Python thread list",
            source: Box::new(error),
        }
    }

    /// Sample one OS thread's Python stack right now, without walking the
    /// other threads. `None` when the thread has no Python frames or could
    /// not be stopped in time.
    ///
    /// # Errors
    /// Returns an error if reading thread/frame state fails.
    pub fn sample_thread_python(
        &mut self,
        thread_id: chronon_process::NativeThreadId,
    ) -> Result<Option<crate::types::FrameList>> {
        self.with_thread_on_demand(thread_id, |sample| {
            (!sample.thread_info.stack.is_empty()).then_some(sample.thread_info.stack)
        })
    }

    /// Raw single-thread capture for the deferred native pipeline: Python
    /// frames plus the raw native stack of `thread_id`, encoded into `reuse`
    /// the same way a periodic sweep encodes a batch.
    ///
    /// Returns the batch, whether the thread was captured, and the result.
    #[doc(hidden)]
    pub fn capture_thread_deferred(
        &mut self,
        state: &mut crate::native::DeferredCaptureState,
        reuse: crate::native::CapturedSampleBatch,
        thread_id: chronon_process::NativeThreadId,
    ) -> (crate::native::CapturedSampleBatch, bool, Result<()>) {
        let mut batch = reuse;
        let outcome = self.with_thread_on_demand(thread_id, |sample| {
            if sample.thread_info.stack.is_empty() && sample.raw_native.is_none() {
                return None;
            }
            push_deferred_sample(
                state,
                &mut batch,
                sample,
                crate::FatalNativeTruncation::KeepPartial,
            );
            Some(())
        });
        self.update_deferred_batch(state, &mut batch);
        match outcome {
            Ok(captured) => (batch, captured.is_some(), Ok(())),
            Err(error) => (batch, false, Err(error)),
        }
    }

    /// Runs a sweep restricted to one thread with the sampling-mode filter
    /// off (an on-demand capture is always interesting, whatever the
    /// thread's GIL or CPU state). When captures need the thread stopped it
    /// is stopped first, which also seizes threads born since the last
    /// discovery pass, and that stop is released on every path. `keep`
    /// decides what to take from the thread's sample.
    fn with_thread_on_demand<T>(
        &mut self,
        thread_id: chronon_process::NativeThreadId,
        keep: impl FnMut(super::OwnedThreadSample) -> Option<T>,
    ) -> Result<Option<T>> {
        #[cfg(target_os = "linux")]
        if self.needs_thread_suspension() {
            let stopped = match self.core.process_controller.as_mut() {
                Some(controller) => controller.stop_for_capture(thread_id, ON_DEMAND_STOP_WAIT)?,
                None => None,
            };
            if stopped.is_none() {
                return Ok(None);
            }
        }
        let result = self.sweep_thread_on_demand(thread_id, keep);
        // The sweep resumes what it stopped; this covers the stop when the
        // sweep failed before reaching the thread.
        #[cfg(target_os = "linux")]
        let released = match self.core.process_controller.as_mut() {
            Some(controller) => controller
                .release_thread_stop(thread_id)
                .map_err(crate::Error::Suspend),
            None => Ok(()),
        };
        let kept = result?;
        #[cfg(target_os = "linux")]
        released?;
        Ok(kept)
    }

    fn sweep_thread_on_demand<T>(
        &mut self,
        thread_id: chronon_process::NativeThreadId,
        mut keep: impl FnMut(super::OwnedThreadSample) -> Option<T>,
    ) -> Result<Option<T>> {
        let Some(tstate) = self.tstate_for_thread(thread_id)? else {
            return Ok(None);
        };
        let previous = (
            self.core.tstate_addr,
            self.core.profiling_config.skip_non_matching_threads,
        );
        self.core.tstate_addr = tstate;
        self.core.profiling_config.skip_non_matching_threads = false;
        let mut kept = None;
        let result = self.sample_threads(false, &mut |event| {
            if let ThreadSampleEvent::Thread(sample) = event {
                if sample.thread_info.thread_id == thread_id {
                    kept = keep(sample);
                }
            }
            Ok(())
        });
        self.core.tstate_addr = previous.0;
        self.core.profiling_config.skip_non_matching_threads = previous.1;
        result.map(|()| kept)
    }

    /// Thread state address for an OS thread. Every sweep records the
    /// threads it visits; a thread not seen yet (new, or a non-holder in
    /// GIL mode) is found by one discovery sweep over all threads.
    fn tstate_for_thread(
        &mut self,
        thread_id: chronon_process::NativeThreadId,
    ) -> Result<Option<chronon_python_engine::ThreadStateAddr>> {
        if let Some(tstate) = self.core.tid_to_tstate.get(&thread_id).copied() {
            return Ok(Some(tstate));
        }
        let previous = (
            self.core.thread_selection,
            self.core.profiling_config.skip_non_matching_threads,
        );
        self.core.thread_selection = crate::ThreadSelection::AllThreads;
        self.core.profiling_config.skip_non_matching_threads = false;
        let result = self.sample_threads(false, &mut |_| Ok(()));
        self.core.thread_selection = previous.0;
        self.core.profiling_config.skip_non_matching_threads = previous.1;
        // A discovery sweep has no next tick to complete deferred stops.
        #[cfg(target_os = "linux")]
        let released = self.release_outstanding_stops();
        result?;
        #[cfg(target_os = "linux")]
        released?;
        Ok(self.core.tid_to_tstate.get(&thread_id).copied())
    }

    /// Whether this unwinder still owns a stop on any target thread.
    #[cfg(target_os = "linux")]
    #[must_use]
    pub fn has_outstanding_stops(&self) -> bool {
        self.core
            .process_controller
            .as_ref()
            .is_some_and(chronon_suspend::ProcessController::has_any_outstanding_stop)
    }

    /// Stream non-empty thread samples without collecting `Vec<ThreadInfo>`.
    ///
    /// # Errors
    /// Returns an error if reading thread/frame state fails or the callback returns an error.
    pub fn for_each_thread_sample<F>(&mut self, mut callback: F) -> Result<()>
    where
        F: FnMut(ThreadSample<'_>) -> Result<()>,
    {
        self.sample_threads(false, &mut |event| {
            let ThreadSampleEvent::Thread(sample) = event else {
                return Ok(());
            };
            emit_nonempty_thread_sample(&sample, &mut callback)
        })
    }

    #[doc(hidden)]
    pub fn capture_deferred_batch(
        &mut self,
        state: &mut crate::native::DeferredCaptureState,
        reuse: crate::native::CapturedSampleBatch,
    ) -> (crate::native::CapturedSampleBatch, u32, Result<()>) {
        let mut batch = reuse;
        let outcome = self.sample_threads(false, &mut |event| {
            let ThreadSampleEvent::Thread(sample) = event else {
                return Ok(());
            };
            if sample.thread_info.stack.is_empty()
                && sample.raw_native.is_none()
                && sample.stop_state == crate::ThreadStopState::None
            {
                return Ok(());
            }
            let fatal_native_truncation = if sample.interpreter_id.is_some() {
                crate::FatalNativeTruncation::FailSample
            } else {
                crate::FatalNativeTruncation::DiscardStack
            };
            push_deferred_sample(state, &mut batch, sample, fatal_native_truncation);
            Ok(())
        });
        self.update_deferred_batch(state, &mut batch);
        let thread_count = batch.thread_count();
        (batch, thread_count, outcome)
    }
}

fn push_deferred_sample(
    state: &mut crate::native::DeferredCaptureState,
    batch: &mut crate::native::CapturedSampleBatch,
    sample: super::OwnedThreadSample,
    fatal_native_truncation: crate::FatalNativeTruncation,
) {
    let super::OwnedThreadSample {
        interpreter_id,
        thread_info,
        stop_state,
        raw_native,
    } = sample;
    state.push(
        batch,
        crate::CapturedThreadSample {
            interpreter_id,
            thread_id: thread_info.thread_id,
            status: thread_info.status,
            frames: &thread_info.stack,
            raw_native,
            fatal_native_truncation,
            incomplete_reason: thread_info.incomplete_reason.as_ref(),
            stop_state,
            #[cfg(target_os = "linux")]
            syscall_description: thread_info
                .syscall
                .as_ref()
                .and_then(|syscall| syscall.description.as_deref()),
        },
    );
}
