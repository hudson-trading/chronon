//! Device work as the collectors see it: one timed event per kernel,
//! memcpy or memset, the stack captured when it was launched, and the
//! default rendering of such events as weighted samples on a pseudo thread.
//! Production of these events lives in the `chronon-gpu` crate.

use std::io;
use std::sync::Arc;

use chronon_unwind::{FrameInfo, FrameList, ThreadStatus};

use super::{Collector, SampleRun};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuEventKind {
    Kernel,
    Memcpy,
    Memset,
}

impl GpuEventKind {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Kernel => "kernel",
            Self::Memcpy => "memcpy",
            Self::Memset => "memset",
        }
    }
}

/// One interval of device work on a stream. Timestamps are microseconds
/// since the Unix epoch on the same timeline as CPU samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuEvent {
    pub kind: GpuEventKind,
    pub device: u32,
    pub context: u32,
    pub stream: u32,
    pub name: Arc<str>,
    pub start_us: u64,
    pub end_us: u64,
    pub bytes: u64,
    pub correlation: u32,
    /// Host thread and time window of the API call that enqueued this work,
    /// when the matching launch record was seen.
    pub launch_thread: Option<u64>,
    pub launch_start_us: Option<u64>,
    pub launch_end_us: Option<u64>,
}

impl GpuEvent {
    #[must_use]
    pub fn duration_us(&self) -> u64 {
        self.end_us.saturating_sub(self.start_us)
    }

    /// Pseudo thread id for sample-only formats: bit 40 set, then device,
    /// context and stream. CUPTI stream ids are only unique within a
    /// context, so the context is part of the identity. Linux tids never
    /// reach bit 40.
    #[must_use]
    pub fn pseudo_thread_id(&self) -> u64 {
        (1u64 << 40)
            | (u64::from(self.device & 0xff) << 32)
            | (u64::from(self.context & 0xffff) << 16)
            | u64::from(self.stream & 0xffff)
    }

    #[must_use]
    pub fn track_name(&self) -> String {
        pseudo_thread_name(self.pseudo_thread_id()).expect("pseudo thread id")
    }
}

/// The display name for a pseudo thread id made by
/// [`GpuEvent::pseudo_thread_id`], or `None` for a real thread id.
#[must_use]
pub fn pseudo_thread_name(thread_id: u64) -> Option<String> {
    if thread_id >> 40 != 1 {
        return None;
    }
    let device = (thread_id >> 32) & 0xff;
    let context = (thread_id >> 16) & 0xffff;
    let stream = thread_id & 0xffff;
    Some(format!("GPU {device} ctx {context} stream {stream}"))
}

/// The stack a thread had when it launched GPU work.
#[derive(Debug, Clone, Copy)]
pub struct LaunchStack<'a> {
    pub correlation: u32,
    pub thread: u64,
    pub launch_us: u64,
    pub capture_us: u64,
    pub frames: &'a FrameList,
    pub via_main_thread: bool,
}

/// Default `collect_gpu`: emit the event as a run of `samples` samples on
/// the stream's pseudo thread. With a launching stack the kernel becomes
/// its leaf; without one it hangs off a synthetic `<GPU n>` root so
/// unattributed time is still visible.
pub(super) fn collect_as_samples<C: Collector + ?Sized>(
    collector: &mut C,
    process_id: i32,
    event: &GpuEvent,
    stack: Option<&FrameList>,
    samples: u64,
) -> io::Result<()> {
    if samples == 0 {
        return Ok(());
    }
    let leaf = FrameInfo::synthetic(&format!("[GPU] {}", event.name));
    let frames = match stack {
        Some(stack) => stack.with_leaf_frame(leaf),
        None => FrameList::owned(vec![
            leaf,
            FrameInfo::synthetic(&format!("stream {}", event.stream)),
            FrameInfo::synthetic(&format!("<GPU {}>", event.device)),
        ]),
    };
    let run = SampleRun {
        first_timestamp_us: event.start_us,
        last_timestamp_us: event.end_us.max(event.start_us),
        count: samples,
        status: ThreadStatus::ON_CPU,
    };
    collector.collect_run(process_id, event.pseudo_thread_id(), run, &frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pseudo_thread_ids_round_trip_to_names() {
        let event = GpuEvent {
            kind: GpuEventKind::Kernel,
            device: 3,
            context: 9,
            stream: 42,
            name: Arc::from(""),
            start_us: 0,
            end_us: 0,
            bytes: 0,
            correlation: 0,
            launch_thread: None,
            launch_start_us: None,
            launch_end_us: None,
        };
        assert_eq!(
            pseudo_thread_name(event.pseudo_thread_id()).as_deref(),
            Some("GPU 3 ctx 9 stream 42")
        );
        assert_eq!(pseudo_thread_name(12345), None);
    }
}
