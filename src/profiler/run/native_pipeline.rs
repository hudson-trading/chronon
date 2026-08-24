use std::io;
#[cfg(target_os = "linux")]
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use chronon_formats::collectors::CaptureMetadata;
use chronon_unwind::{
    CapturedSampleBatch, DeferredCaptureState, DeferredNativeSetup, NativeProcessorSetup,
    NativeSampleProcessor,
};
use crossbeam_channel::{Receiver, Sender, TryRecvError, TrySendError};

use crate::profiler::collector::OwnedRunCollectorRequest;
use crate::profiler::run::sampling::SampleCollection;
#[cfg(target_os = "linux")]
use crate::profiler::run::DeferredSamples;
use crate::profiler::unwinder::InitializedAnyUnwinder;

const QUEUE_CAPACITY: usize = 4_096;

enum WorkerMessage {
    Iteration {
        timestamp_us: u64,
        batch: CapturedSampleBatch,
        clear_deferred: bool,
    },
    Barrier(Sender<chronon_unwind::NativeProcessorStats>),
    Snapshot {
        output: String,
        reply: Sender<io::Result<()>>,
    },
    Finish {
        output: String,
    },
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum NativePipelineError {
    #[error("native processor startup failed: {0}")]
    Startup(#[source] chronon_unwind::Error),
    #[error("native processor stopped unexpectedly")]
    Disconnected,
    #[error("native processor thread panicked")]
    Panicked,
    #[error("native processor output failed: {0}")]
    Output(#[from] io::Error),
}

pub(crate) struct NativePipeline {
    filled: Sender<WorkerMessage>,
    free: Receiver<CapturedSampleBatch>,
    capture: DeferredCaptureState,
    sample_count: Arc<AtomicU64>,
    supports_snapshot: bool,
    cancel: Sender<()>,
    join: Option<JoinHandle<Result<(), NativePipelineError>>>,
    clear_deferred_on_next_iteration: bool,
}

impl NativePipeline {
    pub(crate) fn start(
        request: OwnedRunCollectorRequest,
        setup: DeferredNativeSetup,
        capture_metadata: CaptureMetadata,
        weighted_deferred: bool,
    ) -> Result<(Self, Option<String>), NativePipelineError> {
        let (capture, processor_setup) = setup.into_parts();
        let (filled_tx, filled_rx) = crossbeam_channel::bounded(QUEUE_CAPACITY);
        let (free_tx, free_rx) = crossbeam_channel::bounded(1);
        let (ready_tx, ready_rx) = crossbeam_channel::bounded(1);
        let sample_count = Arc::new(AtomicU64::new(0));
        let (cancel_tx, cancel_rx) = crossbeam_channel::bounded(1);
        let worker_sample_count = Arc::clone(&sample_count);
        let join = std::thread::Builder::new()
            .name("chronon-native-processor".to_string())
            .spawn(move || {
                run_worker(
                    filled_rx,
                    free_tx,
                    request,
                    processor_setup,
                    capture_metadata,
                    weighted_deferred,
                    worker_sample_count,
                    cancel_rx,
                    ready_tx,
                )
            })
            .map_err(NativePipelineError::Output)?;

        let (supports_snapshot, warning) = match ready_rx.recv() {
            Ok(ready) => ready,
            Err(_) => {
                return Err(join_worker(join)
                    .err()
                    .unwrap_or(NativePipelineError::Disconnected));
            }
        };
        Ok((
            Self {
                filled: filled_tx,
                free: free_rx,
                capture,
                sample_count,
                supports_snapshot,
                cancel: cancel_tx,
                join: Some(join),
                clear_deferred_on_next_iteration: false,
            },
            warning,
        ))
    }

    pub(crate) fn collect_iteration(
        &mut self,
        unwinder: &mut InitializedAnyUnwinder,
        timestamp_us: u64,
    ) -> SampleCollection {
        if self.filled.is_full() {
            #[cfg(target_os = "linux")]
            let release_result = unwinder.release_outstanding_stops();
            #[cfg(not(target_os = "linux"))]
            let release_result = Ok(());
            self.clear_deferred_on_next_iteration = true;
            return SampleCollection::Dropped(release_result);
        }
        let batch = match self.free.try_recv() {
            Ok(batch) => batch,
            Err(TryRecvError::Empty) => CapturedSampleBatch::default(),
            Err(TryRecvError::Disconnected) => return processor_gone(unwinder, 0),
        };
        let (batch, thread_count, capture_result) =
            unwinder.capture_deferred_batch(&mut self.capture, batch);
        let clear_deferred = std::mem::take(&mut self.clear_deferred_on_next_iteration);
        let iteration = WorkerMessage::Iteration {
            timestamp_us,
            batch,
            clear_deferred,
        };
        if self.filled.try_send(iteration).is_err() {
            return processor_gone(unwinder, thread_count);
        }
        SampleCollection::Captured(capture_result, thread_count)
    }

    pub(crate) fn sample_count(&self) -> u64 {
        self.sample_count.load(Ordering::Relaxed)
    }

    pub(crate) fn supports_snapshot(&self) -> bool {
        self.supports_snapshot
    }

    pub(crate) fn take_error(&mut self) -> Option<NativePipelineError> {
        if !self.worker_has_stopped() {
            return None;
        }
        Some(self.worker_stopped_error())
    }

    pub(crate) fn snapshot(&mut self, output: &str) -> io::Result<()> {
        self.request(|reply| WorkerMessage::Snapshot {
            output: output.to_string(),
            reply,
        })
        .map_err(pipeline_error_to_io)?
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn clear_deferred(&mut self) {
        self.clear_deferred_on_next_iteration = true;
    }

    pub(crate) fn drain(
        &mut self,
    ) -> Result<chronon_unwind::NativeProcessorStats, NativePipelineError> {
        self.request(WorkerMessage::Barrier)
    }

    pub(crate) fn finish(mut self, output: &str) -> Result<(), NativePipelineError> {
        self.filled
            .send(WorkerMessage::Finish {
                output: output.to_string(),
            })
            .map_err(|_| self.worker_stopped_error())?;
        self.join
            .take()
            .map_or(Err(NativePipelineError::Disconnected), join_worker)
    }

    fn worker_stopped_error(&mut self) -> NativePipelineError {
        if let Some(join) = self.join.take() {
            return join_worker(join)
                .err()
                .unwrap_or(NativePipelineError::Disconnected);
        }
        NativePipelineError::Disconnected
    }

    fn worker_has_stopped(&self) -> bool {
        self.join.as_ref().is_some_and(JoinHandle::is_finished)
    }

    fn request<T>(
        &mut self,
        message: impl FnOnce(Sender<T>) -> WorkerMessage,
    ) -> Result<T, NativePipelineError> {
        let (reply, response) = crossbeam_channel::bounded(1);
        self.filled
            .send(message(reply))
            .map_err(|_| self.worker_stopped_error())?;
        response.recv().map_err(|_| self.worker_stopped_error())
    }
}

fn processor_gone(_unwinder: &mut InitializedAnyUnwinder, thread_count: u32) -> SampleCollection {
    #[cfg(target_os = "linux")]
    if let Err(error) = _unwinder.release_outstanding_stops() {
        return SampleCollection::Captured(Err(error), thread_count);
    }
    SampleCollection::Captured(
        Err(chronon::Error::InvalidData(
            "native processor stopped unexpectedly".to_string(),
        )),
        thread_count,
    )
}

fn pipeline_error_to_io(error: NativePipelineError) -> io::Error {
    match error {
        NativePipelineError::Output(error) => error,
        error => io::Error::other(error),
    }
}

fn join_worker(
    join: JoinHandle<Result<(), NativePipelineError>>,
) -> Result<(), NativePipelineError> {
    join.join().unwrap_or(Err(NativePipelineError::Panicked))
}

impl Drop for NativePipeline {
    fn drop(&mut self) {
        if let Some(join) = self.join.take() {
            let _ = self.cancel.try_send(());
            let _ = join.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_worker(
    filled: Receiver<WorkerMessage>,
    free: Sender<CapturedSampleBatch>,
    request: OwnedRunCollectorRequest,
    setup: NativeProcessorSetup,
    capture_metadata: CaptureMetadata,
    weighted_deferred: bool,
    sample_count: Arc<AtomicU64>,
    cancel: Receiver<()>,
    ready: Sender<(bool, Option<String>)>,
) -> Result<(), NativePipelineError> {
    #[cfg(target_os = "linux")]
    let interval_us = request.sample_interval_us;
    #[cfg(not(target_os = "linux"))]
    let _ = weighted_deferred;
    let process_id = request.pid;
    let (mut collector, warning) = request.build().map_err(NativePipelineError::Output)?;
    collector.set_capture_metadata(&capture_metadata);
    let supports_snapshot = collector.supports_snapshot();
    let mut processor = NativeSampleProcessor::new(setup).map_err(NativePipelineError::Startup)?;
    #[cfg(target_os = "linux")]
    let mut deferred = DeferredSamples::new(
        process_id,
        interval_us.map(NonZeroU64::get),
        weighted_deferred,
    );
    if ready.send((supports_snapshot, warning)).is_err() {
        return Ok(());
    }

    loop {
        let message = crossbeam_channel::select_biased! {
            recv(cancel) -> _ => return Ok(()),
            recv(filled) -> message => match message {
                Ok(message) => message,
                Err(_) => return Ok(()),
            },
        };
        match message {
            WorkerMessage::Iteration {
                timestamp_us,
                batch,
                clear_deferred,
            } => {
                #[cfg(target_os = "linux")]
                if clear_deferred {
                    deferred.clear();
                }
                #[cfg(not(target_os = "linux"))]
                let _ = clear_deferred;
                let batch = processor.process_batch(batch, |sample| {
                    #[cfg(target_os = "linux")]
                    {
                        deferred.collect(collector.as_mut(), timestamp_us, sample)
                    }
                    #[cfg(not(target_os = "linux"))]
                    {
                        if sample.frames.is_empty() {
                            return Ok(());
                        }
                        collector.collect(
                            process_id,
                            sample.thread_id.as_u64(),
                            timestamp_us,
                            sample.frames,
                            sample.status,
                        )
                    }
                })?;
                sample_count.store(collector.sample_count(), Ordering::Relaxed);
                match free.try_send(batch) {
                    Ok(()) | Err(TrySendError::Full(_)) => {}
                    Err(TrySendError::Disconnected(_)) => return Ok(()),
                }
            }
            WorkerMessage::Barrier(reply) => {
                let _ = reply.send(processor.stats());
            }
            WorkerMessage::Snapshot { output, reply } => {
                let result = collector.snapshot(&output);
                let _ = reply.send(result);
            }
            WorkerMessage::Finish { output } => {
                return collector
                    .finish(&output)
                    .map_err(NativePipelineError::Output);
            }
        }
    }
}
