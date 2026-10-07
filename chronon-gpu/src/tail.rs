//! Follows the shim's trace file while the target runs and turns records
//! into [`GpuEvent`]s on the profile timeline.
//!
//! Kernel records only carry a correlation id. The launch API record
//! carries the host thread and time window, and the two can arrive in
//! either order, so launches are remembered and activities that arrive
//! first wait briefly for their launch record.

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{self, Read, Seek};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chronon_formats::collectors::{GpuEvent, GpuEventKind};

use crate::clock::ClockAnchor;
use crate::trace::{ActivityKind, ApiCall, GpuActivity, Record, RecordDecoder};

/// A launch stays in the map after it matches because one `cudaGraphLaunch`
/// produces a kernel record per graph node, all with its correlation id.
/// Launches age out in arrival order.
const MAX_PENDING_LAUNCHES: usize = 1 << 18;
/// How long an activity waits for its launch record before being emitted
/// without attribution.
const LAUNCH_WAIT: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(20);

#[derive(Debug, Default)]
pub struct TailStats {
    pub activities: AtomicU64,
    pub busy_ns: AtomicU64,
    /// The shim wrote its header: CUDA initialized in the target.
    pub shim_loaded: AtomicBool,
    /// Last status the shim reported: `(is_error, message)`.
    pub status: Mutex<Option<(bool, String)>>,
}

struct EventAssembler {
    anchor: ClockAnchor,
    launches: HashMap<u32, ApiCall>,
    launch_order: VecDeque<u32>,
    waiting: Vec<(GpuActivity, Instant)>,
    stats: Arc<TailStats>,
}

impl EventAssembler {
    fn push(&mut self, record: Record, emit: &mut dyn FnMut(GpuEvent)) {
        match record {
            Record::Header(_) => self.stats.shim_loaded.store(true, Ordering::Release),
            Record::Status { error, message } => {
                if let Ok(mut status) = self.stats.status.lock() {
                    *status = Some((error, message));
                }
            }
            Record::Api(call) => {
                if self.launches.len() >= MAX_PENDING_LAUNCHES {
                    if let Some(old) = self.launch_order.pop_front() {
                        self.launches.remove(&old);
                    }
                }
                let correlation = call.correlation;
                if self.launches.insert(correlation, call).is_none() {
                    self.launch_order.push_back(correlation);
                }
                self.flush_waiting(emit);
            }
            Record::Activity(activity) => {
                self.stats.activities.fetch_add(1, Ordering::Relaxed);
                self.stats.busy_ns.fetch_add(
                    activity.end_ns.saturating_sub(activity.start_ns),
                    Ordering::Relaxed,
                );
                match self.launches.get(&activity.correlation) {
                    Some(launch) => emit(self.event(activity, Some(launch))),
                    None => self.waiting.push((activity, Instant::now())),
                }
            }
        }
    }

    fn flush_waiting(&mut self, emit: &mut dyn FnMut(GpuEvent)) {
        let mut index = 0;
        while index < self.waiting.len() {
            let correlation = self.waiting[index].0.correlation;
            if let Some(launch) = self.launches.get(&correlation) {
                let (activity, _) = self.waiting.swap_remove(index);
                emit(self.event(activity, Some(launch)));
            } else {
                index += 1;
            }
        }
    }

    /// Emits activities that have waited longer than `LAUNCH_WAIT` without
    /// their launch record. With `force` everything waiting is emitted.
    fn expire(&mut self, force: bool, emit: &mut dyn FnMut(GpuEvent)) {
        let now = Instant::now();
        let mut index = 0;
        while index < self.waiting.len() {
            if force || now.duration_since(self.waiting[index].1) > LAUNCH_WAIT {
                let (activity, _) = self.waiting.swap_remove(index);
                emit(self.event(activity, None));
            } else {
                index += 1;
            }
        }
    }

    fn event(&self, activity: GpuActivity, launch: Option<&ApiCall>) -> GpuEvent {
        let (kind, name, bytes) = match activity.kind {
            ActivityKind::Kernel { name } => (GpuEventKind::Kernel, name, 0),
            ActivityKind::Memcpy { copy, bytes } => {
                (GpuEventKind::Memcpy, Arc::from(copy.label()), bytes)
            }
            ActivityKind::Memset { bytes } => (GpuEventKind::Memset, Arc::from("memset"), bytes),
        };
        GpuEvent {
            kind,
            device: activity.device,
            context: activity.context,
            stream: activity.stream,
            name,
            start_us: self.anchor.to_epoch_us(activity.start_ns),
            end_us: self.anchor.to_epoch_us(activity.end_ns),
            bytes,
            correlation: activity.correlation,
            launch_thread: launch.map(|l| u64::from(l.thread)),
            launch_start_us: launch.map(|l| self.anchor.to_epoch_us(l.start_ns)),
            launch_end_us: launch.map(|l| self.anchor.to_epoch_us(l.end_ns)),
        }
    }
}

/// Follows `path` until `stop` is set, calling `emit` for every event.
///
/// Sampling has ended by the time `stop` is set. If the target has exited
/// its `atexit` flush already landed in the file; if it is still running
/// (the session hit its duration) nothing it writes from now on can be
/// attributed, so one final read is enough either way.
///
/// # Errors
/// Returns an I/O error when the file cannot be read or has a bad header.
pub fn follow(
    path: &Path,
    anchor: ClockAnchor,
    stop: &AtomicBool,
    stats: Arc<TailStats>,
    mut emit: impl FnMut(GpuEvent),
) -> io::Result<()> {
    let mut file: Option<File> = None;
    let mut decoder = RecordDecoder::new();
    let mut assembler = EventAssembler {
        anchor,
        launches: HashMap::new(),
        launch_order: VecDeque::new(),
        waiting: Vec::new(),
        stats,
    };
    let mut buffer = vec![0u8; 1 << 20];
    let mut read_all = |file: &mut File,
                        decoder: &mut RecordDecoder,
                        assembler: &mut EventAssembler,
                        emit: &mut dyn FnMut(GpuEvent)|
     -> io::Result<bool> {
        let mut progressed = false;
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            progressed = true;
            decoder
                .feed(&buffer[..read], |record| assembler.push(record, emit))
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        }
        // Clear EOF so the next read sees appended bytes.
        file.stream_position()?;
        Ok(progressed)
    };
    loop {
        if file.is_none() {
            match File::open(path) {
                Ok(f) => file = Some(f),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        let progressed = match file.as_mut() {
            Some(f) => read_all(f, &mut decoder, &mut assembler, &mut emit)?,
            None => false,
        };
        assembler.expire(false, &mut emit);
        if stop.load(Ordering::Acquire) {
            break;
        }
        if !progressed {
            std::thread::sleep(POLL_INTERVAL);
        }
    }
    // One last pass for bytes written between the final read and exit.
    if let Some(f) = file.as_mut() {
        read_all(f, &mut decoder, &mut assembler, &mut emit)?;
    }
    assembler.expire(true, &mut emit);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trace::test_support::*;

    fn assembler() -> EventAssembler {
        EventAssembler {
            anchor: ClockAnchor {
                monotonic_ns: 0,
                epoch_us: 1_000,
            },
            launches: HashMap::new(),
            launch_order: VecDeque::new(),
            waiting: Vec::new(),
            stats: Arc::new(TailStats::default()),
        }
    }

    fn decode(bytes: &[u8]) -> Vec<Record> {
        let mut records = Vec::new();
        RecordDecoder::new()
            .feed(bytes, |r| records.push(r))
            .unwrap();
        records
    }

    #[test]
    fn pairs_activity_with_launch_in_either_order() {
        let mut bytes = header(1);
        bytes.extend(string_record(1, "k"));
        bytes.extend(api_record(5, 77, 100_000, 110_000));
        bytes.extend(kernel_record(1, 2, 5, 200_000, 300_000));
        bytes.extend(kernel_record(1, 2, 6, 400_000, 500_000));
        bytes.extend(api_record(6, 78, 150_000, 160_000));
        let mut events = Vec::new();
        let mut assembler = assembler();
        for record in decode(&bytes) {
            assembler.push(record, &mut |e| events.push(e));
        }
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].launch_thread, Some(77));
        assert_eq!(events[0].launch_start_us, Some(1_100));
        assert_eq!((events[0].start_us, events[0].end_us), (1_200, 1_300));
        assert_eq!(events[1].launch_thread, Some(78));
        assert_eq!(events[1].correlation, 6);
    }

    #[test]
    fn graph_launch_attributes_every_node_kernel() {
        let mut bytes = header(1);
        bytes.extend(string_record(1, "node"));
        bytes.extend(api_record(5, 77, 100_000, 110_000));
        for i in 0..3u64 {
            bytes.extend(kernel_record(
                1,
                2,
                5,
                200_000 + i * 10_000,
                205_000 + i * 10_000,
            ));
        }
        let mut events = Vec::new();
        let mut assembler = assembler();
        for record in decode(&bytes) {
            assembler.push(record, &mut |e| events.push(e));
        }
        assert_eq!(events.len(), 3);
        assert!(events.iter().all(|e| e.launch_thread == Some(77)));
    }

    #[test]
    fn unmatched_activity_is_emitted_on_force_without_launch() {
        let mut bytes = header(1);
        bytes.extend(string_record(1, "k"));
        bytes.extend(kernel_record(1, 2, 9, 200_000, 300_000));
        let mut events = Vec::new();
        let mut assembler = assembler();
        for record in decode(&bytes) {
            assembler.push(record, &mut |e| events.push(e));
        }
        assert!(events.is_empty());
        assembler.expire(true, &mut |e| events.push(e));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].launch_thread, None);
        assert_eq!(&*events[0].name, "k");
    }
}
