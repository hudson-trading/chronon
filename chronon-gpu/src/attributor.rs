//! GPU events: attribution to the stack captured at launch.
//!
//! [`GpuAttributor`] wraps the real collector. When the shim's launch notice
//! arrives, the sampling side captures the launching thread's stack and
//! hands it over through [`Collector::collect_launch`] keyed by correlation
//! id. Kernel events arriving from the tail are matched to their capture,
//! or to the latest earlier capture on the same thread when the launch was
//! rate-limited.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use chronon_formats::collectors::{
    CaptureMetadata, Collector, GpuEvent, LaunchStack, OpcodeLabels, ReplaySampleInfo, SampleRun,
};
use chronon_unwind::{FrameInfo, FrameList, ThreadStatus};

/// Events drained per sample so a burst of kernels cannot stall sampling.
const DRAIN_BUDGET: usize = 256;
/// Captures older than this with no matching kernel are dropped.
const CAPTURE_TTL_US: u64 = 10_000_000;
/// Hard cap on pending captures (a runaway launcher with no kernel records).
const MAX_PENDING_CAPTURES: usize = 1 << 16;
/// A kernel event is held until the sample timeline has passed its launch
/// by this much. Launch captures travel through the native pipeline's
/// queue behind earlier sweeps, while kernel events come straight from the
/// tail, so without this an event could be matched before its capture was
/// stored. Covers the capture latency with a wide margin.
const SETTLE_US: u64 = 5_000;
const SETTLE_INTERVALS: u64 = 4;
/// Launch-to-capture latencies kept for the summary.
const MAX_LATENCY_SAMPLES: usize = 1 << 16;

#[derive(Debug, Default)]
pub struct GpuAttributionStats {
    pub attributed: AtomicU64,
    /// Launch-to-capture latency in microseconds, one entry per capture.
    pub latencies_us: Mutex<Vec<u32>>,
}

struct StoredCapture {
    launch_us: u64,
    frames: FrameList,
    via_main_thread: bool,
    thread: u64,
}

pub struct GpuAttributor {
    inner: Box<dyn Collector>,
    events: Receiver<GpuEvent>,
    events_closed: bool,
    /// Capture per correlation id, waiting for its kernel record.
    by_correlation: HashMap<u32, StoredCapture>,
    arrival: VecDeque<(u32, u64)>,
    /// Events waiting for the sample timeline to pass their launch.
    pending_events: VecDeque<GpuEvent>,
    latest_sample_us: u64,
    /// Recent captures per launching thread, newest last, for launches the
    /// shim rate-limited: their kernel record arrives long after later
    /// launches were captured, so the latest capture is not the right one.
    by_thread: HashMap<u64, VecDeque<Rc<StoredCapture>>>,
    sample_interval_us: u64,
    stats: Arc<GpuAttributionStats>,
    last_process_id: Option<i32>,
}

impl GpuAttributor {
    #[must_use]
    pub fn new(
        inner: Box<dyn Collector>,
        events: Receiver<GpuEvent>,
        sample_interval_us: u64,
        stats: Arc<GpuAttributionStats>,
    ) -> Self {
        Self {
            inner,
            events,
            events_closed: false,
            by_correlation: HashMap::new(),
            arrival: VecDeque::new(),
            pending_events: VecDeque::new(),
            latest_sample_us: 0,
            by_thread: HashMap::new(),
            sample_interval_us: sample_interval_us.max(1),
            stats,
            last_process_id: None,
        }
    }

    fn store_capture(&mut self, capture: &LaunchStack<'_>) {
        if capture.frames.is_empty() {
            return;
        }
        if let Ok(mut latencies) = self.stats.latencies_us.lock() {
            if latencies.len() < MAX_LATENCY_SAMPLES {
                let latency = capture.capture_us.saturating_sub(capture.launch_us);
                latencies.push(u32::try_from(latency).unwrap_or(u32::MAX));
            }
        }
        let shared = Rc::new(StoredCapture {
            launch_us: capture.launch_us,
            frames: capture.frames.clone(),
            via_main_thread: capture.via_main_thread,
            thread: capture.thread,
        });
        let history = self.by_thread.entry(capture.thread).or_default();
        let oldest_kept = capture.launch_us.saturating_sub(CAPTURE_TTL_US);
        while history
            .front()
            .is_some_and(|c| c.launch_us < oldest_kept || history.len() >= MAX_PENDING_CAPTURES)
        {
            history.pop_front();
        }
        history.push_back(Rc::clone(&shared));
        if self.by_correlation.len() >= MAX_PENDING_CAPTURES {
            if let Some((old, _)) = self.arrival.pop_front() {
                self.by_correlation.remove(&old);
            }
        }
        self.arrival
            .push_back((capture.correlation, capture.launch_us));
        self.by_correlation.insert(
            capture.correlation,
            StoredCapture {
                launch_us: shared.launch_us,
                frames: shared.frames.clone(),
                via_main_thread: shared.via_main_thread,
                thread: shared.thread,
            },
        );
    }

    fn expire_captures(&mut self, now_us: u64) {
        while let Some((correlation, launch_us)) = self.arrival.front().copied() {
            if launch_us.saturating_add(CAPTURE_TTL_US) > now_us {
                break;
            }
            self.arrival.pop_front();
            self.by_correlation.remove(&correlation);
        }
    }

    /// Whole sampling intervals to charge for `event`. The fractional part
    /// is rounded up with probability equal to the fraction, keyed on the
    /// correlation id so the result is reproducible: a 900 µs kernel then
    /// earns a sample nine times out of ten and a 100 µs one once, which
    /// keeps every kernel's share unbiased without any carried state.
    fn samples_for(&self, event: &GpuEvent) -> u64 {
        let interval = self.sample_interval_us;
        let whole = event.duration_us() / interval;
        let remainder = event.duration_us() % interval;
        let draw = splitmix64(u64::from(event.correlation) ^ event.start_us) % interval;
        whole + u64::from(draw < remainder)
    }

    fn deliver(&mut self, process_id: i32, event: GpuEvent) -> io::Result<()> {
        let samples = self.samples_for(&event);
        let (frames, via_main, thread) = match self.by_correlation.remove(&event.correlation) {
            Some(stored) => (Some(stored.frames), stored.via_main_thread, stored.thread),
            None => {
                // Rate-limited launch: the newest capture on the same
                // thread at or before this launch.
                let launch_us = event.launch_start_us.unwrap_or(event.start_us);
                match event.launch_thread.and_then(|tid| {
                    let history = self.by_thread.get(&tid)?;
                    let index = history.partition_point(|c| c.launch_us <= launch_us);
                    index.checked_sub(1).and_then(|i| history.get(i))
                }) {
                    Some(stored) => (
                        Some(stored.frames.clone()),
                        stored.via_main_thread,
                        stored.thread,
                    ),
                    None => (None, false, 0),
                }
            }
        };
        if frames.is_some() {
            self.stats.attributed.fetch_add(1, Ordering::Relaxed);
        }
        let marked = frames
            .as_ref()
            .filter(|_| samples > 0 && via_main)
            .map(|frames| {
                frames.with_leaf_frame(FrameInfo::synthetic(&format!(
                    "<launched from thread {thread}, stack of main thread>"
                )))
            });
        let stack = marked.as_ref().or(frames.as_ref());
        self.inner.collect_gpu(process_id, &event, stack, samples)
    }

    fn settled(&self, event: &GpuEvent) -> bool {
        let anchor = event.launch_end_us.unwrap_or(event.start_us);
        let settle = SETTLE_US.max(self.sample_interval_us.saturating_mul(SETTLE_INTERVALS));
        anchor.saturating_add(settle) <= self.latest_sample_us
    }

    fn deliver_settled(&mut self, process_id: i32, all: bool) -> io::Result<()> {
        let mut index = 0;
        while index < self.pending_events.len() {
            if all || self.settled(&self.pending_events[index]) {
                let event = self.pending_events.remove(index).expect("index in range");
                self.deliver(process_id, event)?;
            } else {
                index += 1;
            }
        }
        Ok(())
    }

    fn drain(&mut self, process_id: i32, now_us: u64) -> io::Result<()> {
        self.latest_sample_us = self.latest_sample_us.max(now_us);
        self.expire_captures(now_us);
        if !self.events_closed {
            for _ in 0..DRAIN_BUDGET {
                match self.events.try_recv() {
                    Ok(event) => self.pending_events.push_back(event),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.events_closed = true;
                        break;
                    }
                }
            }
        }
        if self.pending_events.is_empty() {
            return Ok(());
        }
        self.deliver_settled(process_id, false)
    }

    fn drain_to_end(&mut self, process_id: i32) -> io::Result<()> {
        if !self.events_closed {
            while let Ok(event) = self.events.recv() {
                self.pending_events.push_back(event);
            }
            self.events_closed = true;
        }
        self.deliver_settled(process_id, true)
    }
}

impl Collector for GpuAttributor {
    fn collect(
        &mut self,
        process_id: i32,
        thread_id: u64,
        timestamp_us: u64,
        frame_list: &FrameList,
        status: ThreadStatus,
    ) -> io::Result<()> {
        self.last_process_id = Some(process_id);
        self.drain(process_id, timestamp_us)?;
        self.inner
            .collect(process_id, thread_id, timestamp_us, frame_list, status)
    }

    fn collect_run(
        &mut self,
        process_id: i32,
        thread_id: u64,
        run: SampleRun,
        frame_list: &FrameList,
    ) -> io::Result<()> {
        self.last_process_id = Some(process_id);
        self.drain(process_id, run.last_timestamp_us)?;
        self.inner
            .collect_run(process_id, thread_id, run, frame_list)
    }

    fn collect_gpu(
        &mut self,
        process_id: i32,
        event: &GpuEvent,
        stack: Option<&FrameList>,
        samples: u64,
    ) -> io::Result<()> {
        self.inner.collect_gpu(process_id, event, stack, samples)
    }

    fn collect_launch(&mut self, _process_id: i32, launch: &LaunchStack<'_>) -> io::Result<()> {
        self.store_capture(launch);
        Ok(())
    }

    fn snapshot(&mut self, output: &str) -> io::Result<()> {
        self.inner.snapshot(output)
    }

    fn supports_snapshot(&self) -> bool {
        self.inner.supports_snapshot()
    }

    fn finish(mut self: Box<Self>, output: &str) -> io::Result<()> {
        let process_id = self.last_process_id.unwrap_or(0);
        self.drain_to_end(process_id)?;
        self.inner.finish(output)
    }

    fn set_capture_metadata(&mut self, metadata: &CaptureMetadata) {
        self.inner.set_capture_metadata(metadata);
    }

    fn set_opcode_labels(&mut self, opcode_labels: Option<OpcodeLabels>) {
        self.inner.set_opcode_labels(opcode_labels);
    }

    fn replay_prepare_sample(
        &mut self,
        process_id: i32,
        thread_id: u64,
        timestamp_us: u64,
        status: ThreadStatus,
    ) -> io::Result<bool> {
        self.inner
            .replay_prepare_sample(process_id, thread_id, timestamp_us, status)
    }

    fn replay_collect_prepared(
        &mut self,
        process_id: i32,
        thread_id: u64,
        frame_list: &FrameList,
        samples: &[ReplaySampleInfo],
    ) -> io::Result<()> {
        self.inner
            .replay_collect_prepared(process_id, thread_id, frame_list, samples)
    }

    fn sample_count(&self) -> u64 {
        self.inner.sample_count()
    }
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chronon_formats::collectors::GpuEventKind;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::mpsc;

    type Runs = Rc<RefCell<Vec<(u64, u64, Vec<String>)>>>;

    #[derive(Default)]
    struct Recorder {
        runs: Runs,
    }

    impl Collector for Recorder {
        fn collect(
            &mut self,
            _: i32,
            _: u64,
            _: u64,
            _: &FrameList,
            _: ThreadStatus,
        ) -> io::Result<()> {
            Ok(())
        }
        fn collect_run(
            &mut self,
            _: i32,
            thread_id: u64,
            run: SampleRun,
            frame_list: &FrameList,
        ) -> io::Result<()> {
            let names = frame_list
                .iter_all_flamegraph_order()
                .map(|frame| frame.func_name().to_owned())
                .collect();
            self.runs.borrow_mut().push((thread_id, run.count, names));
            Ok(())
        }
        fn snapshot(&mut self, _: &str) -> io::Result<()> {
            Ok(())
        }
        fn finish(self: Box<Self>, _: &str) -> io::Result<()> {
            Ok(())
        }
        fn sample_count(&self) -> u64 {
            0
        }
    }

    fn event(correlation: u32, launch: Option<(u64, u64)>) -> GpuEvent {
        GpuEvent {
            kind: GpuEventKind::Kernel,
            device: 0,
            context: 1,
            stream: 7,
            name: Arc::from("sgemm"),
            start_us: 10_000,
            end_us: 14_000,
            bytes: 0,
            correlation,
            launch_thread: launch.map(|(tid, _)| tid),
            launch_start_us: launch.map(|(_, ts)| ts),
            launch_end_us: launch.map(|(_, ts)| ts + 50),
        }
    }

    fn stack(func: &str) -> FrameList {
        FrameList::owned(vec![
            FrameInfo::synthetic(func),
            FrameInfo::synthetic("main"),
        ])
    }

    fn launch<'a>(
        correlation: u32,
        thread: u64,
        launch_us: u64,
        frames: &'a FrameList,
    ) -> LaunchStack<'a> {
        LaunchStack {
            correlation,
            thread,
            launch_us,
            capture_us: launch_us + 30,
            frames,
            via_main_thread: false,
        }
    }

    fn attributor() -> (GpuAttributor, mpsc::Sender<GpuEvent>, Runs) {
        let recorder = Recorder::default();
        let runs = Rc::clone(&recorder.runs);
        let (sender, receiver) = mpsc::channel();
        let a = GpuAttributor::new(
            Box::new(recorder),
            receiver,
            1_000,
            Arc::new(GpuAttributionStats::default()),
        );
        (a, sender, runs)
    }

    #[test]
    fn exact_capture_wins_and_previous_capture_covers_rate_limited_launches() {
        let (mut a, es, runs) = attributor();
        let one = stack("launch_one");
        a.collect_launch(42, &launch(1, 77, 9_000, &one)).unwrap();
        es.send(event(1, Some((77, 9_000)))).unwrap();
        // Launch 2 on the same thread was rate-limited: no capture, later launch.
        es.send(event(2, Some((77, 9_050)))).unwrap();
        // Launch 3 happened before the only capture: nothing to borrow.
        es.send(event(3, Some((77, 8_000)))).unwrap();
        // Unknown thread.
        es.send(event(4, Some((99, 9_100)))).unwrap();
        drop(es);
        Box::new(a).finish("").unwrap();
        let runs = runs.borrow();
        assert_eq!(runs.len(), 4);
        assert_eq!(runs[0].2, ["main", "launch_one", "[GPU] sgemm"]);
        assert_eq!(runs[1].2, ["main", "launch_one", "[GPU] sgemm"]);
        assert_eq!(runs[2].2, ["<GPU 0>", "stream 7", "[GPU] sgemm"]);
        assert_eq!(runs[3].2, ["<GPU 0>", "stream 7", "[GPU] sgemm"]);
        assert_eq!(runs[0].0, (1 << 40) | (1 << 16) | 7);
    }

    #[test]
    fn events_wait_until_the_sample_timeline_passes_their_launch() {
        let (mut a, es, runs) = attributor();
        es.send(event(1, Some((77, 9_000)))).unwrap();
        let early = stack("early");
        a.collect(42, 77, 5_000, &early, ThreadStatus::empty())
            .unwrap();
        assert!(runs.borrow().is_empty(), "event must wait for the capture");
        let one = stack("launch_one");
        a.collect_launch(42, &launch(1, 77, 9_000, &one)).unwrap();
        a.collect(42, 77, 20_000, &early, ThreadStatus::empty())
            .unwrap();
        assert_eq!(runs.borrow()[0].2, ["main", "launch_one", "[GPU] sgemm"]);
    }

    #[test]
    fn main_thread_fallback_is_marked() {
        let (mut a, es, runs) = attributor();
        let backward = stack("backward");
        let mut c = launch(1, 4242, 9_000, &backward);
        c.via_main_thread = true;
        a.collect_launch(42, &c).unwrap();
        es.send(event(1, Some((4242, 9_000)))).unwrap();
        drop(es);
        Box::new(a).finish("").unwrap();
        assert_eq!(
            runs.borrow()[0].2,
            [
                "main",
                "backward",
                "<launched from thread 4242, stack of main thread>",
                "[GPU] sgemm"
            ]
        );
    }

    #[test]
    fn sub_interval_kernels_are_weighted_proportionally() {
        let (a, es, runs) = attributor();
        // Alternating 900 us "big" and 100 us "small" kernels: "big" must
        // get about nine times the samples of "small".
        for i in 0..2_000u32 {
            let mut e = event(i, None);
            e.name = Arc::from(if i % 2 == 0 { "big" } else { "small" });
            e.start_us = 10_000 + u64::from(i) * 500;
            e.end_us = e.start_us + if i % 2 == 0 { 900 } else { 100 };
            es.send(e).unwrap();
        }
        drop(es);
        Box::new(a).finish("").unwrap();
        let runs = runs.borrow();
        let weight = |name: &str| -> u64 {
            runs.iter()
                .filter(|(_, _, f)| f[2] == format!("[GPU] {name}"))
                .map(|(_, c, _)| c)
                .sum()
        };
        assert!((850..=950).contains(&weight("big")));
        assert!((60..=140).contains(&weight("small")));
    }
}
