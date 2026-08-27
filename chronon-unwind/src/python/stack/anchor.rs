//! Remote I/O for the frame-cache anchor protocol.
//!
//! The anchor is the cooperative bookmark pair
//! `(tstate->last_profiled_frame, tstate->last_profiled_frame_seq)`. The
//! profiler writes the frame word; `CPython` owns the sequence, bumping it
//! every time a bookmarked frame leaves the stack. This module is the only
//! code that issues dedicated anchor I/O; the per-sample initial read
//! arrives for free inside the bulk thread-state snapshot.
//!
//! Anchor sites are created only for a thread whose interpreter pointer
//! still matches the interpreter being sampled. A freed tstate's
//! back-pointer will not match, which keeps these writes out of reallocated
//! target memory.

use crate::{Error, ProcessMemory, Result};
use chronon_process::{NativeThreadId, RemoteAddress, RemoteRead, StructOffset};
use chronon_python_engine::{get_member_usize, FrameAddr, ThreadStateAddr};

use crate::cache::FrameCacheAnchor;

/// Both anchor field offsets, resolved once per walk.
#[derive(Clone, Copy)]
pub(crate) struct AnchorOffsets {
    pub(crate) frame: StructOffset,
    pub(crate) sequence: StructOffset,
}

/// One thread's writable anchor.
#[derive(Clone, Copy)]
pub(crate) struct AnchorSite {
    pub(crate) tstate: ThreadStateAddr,
    pub(crate) offsets: AnchorOffsets,
    /// Diagnostics only.
    pub(crate) tid: NativeThreadId,
}

impl AnchorSite {
    fn field(self, offset: StructOffset, what: &'static str) -> Result<RemoteAddress> {
        self.tstate
            .as_remote()
            .checked_offset(offset)
            .ok_or(Error::IntegerOverflow(what))
    }
}

const WORD: usize = std::mem::size_of::<usize>();

/// The three fields of a gate read are read in one contiguous window when
/// they span at most this many bytes (CPython 3.15: `current_frame` at +72,
/// the anchor pair at +88/+96, a 32-byte span), else as three iovecs.
const WINDOW: usize = 64;

pub(crate) struct AnchorRead {
    pub(crate) anchor: FrameCacheAnchor,
    pub(crate) top: FrameAddr,
    pub(crate) read_count: u64,
    pub(crate) bytes_read: u64,
}

/// Read the anchor pair and `tstate->current_frame` in one call.
pub(crate) fn read_anchor_and_top<P: ProcessMemory>(
    process: &P,
    site: AnchorSite,
    current_frame_offset: StructOffset,
) -> Result<AnchorRead> {
    let frame = site.offsets.frame.as_usize();
    let sequence = site.offsets.sequence.as_usize();
    let top = current_frame_offset.as_usize();
    let lo = frame.min(sequence).min(top);
    let hi = frame
        .max(sequence)
        .max(top)
        .checked_add(WORD)
        .ok_or(Error::IntegerOverflow("frame-cache gate window"))?;

    let mut frame_bytes = [0; WORD];
    let mut sequence_bytes = [0; WORD];
    let mut top_bytes = [0; WORD];
    if hi - lo <= WINDOW {
        let mut window = [0; WINDOW];
        let base = site.field(StructOffset::new(lo), "frame-cache gate window")?;
        process.read(base, &mut window[..hi - lo])?;
        return Ok(AnchorRead {
            anchor: FrameCacheAnchor {
                frame: FrameAddr::new(get_member_usize(&window, frame - lo)?),
                sequence: get_member_usize(&window, sequence - lo)?,
            },
            top: FrameAddr::new(get_member_usize(&window, top - lo)?),
            read_count: 1,
            bytes_read: (hi - lo) as u64,
        });
    }
    // Read the sequence last: it validates both addresses against frame reuse
    // while a split vectored read is in flight.
    let mut reads = [
        RemoteRead::new(
            site.field(site.offsets.frame, "frame-cache marker address")?,
            &mut frame_bytes,
        ),
        RemoteRead::new(
            site.field(current_frame_offset, "current_frame address")?,
            &mut top_bytes,
        ),
        RemoteRead::new(
            site.field(site.offsets.sequence, "frame-cache sequence address")?,
            &mut sequence_bytes,
        ),
    ];
    process.read_vectored(&mut reads)?;
    Ok(AnchorRead {
        anchor: FrameCacheAnchor {
            frame: FrameAddr::new(get_member_usize(&frame_bytes, 0)?),
            sequence: get_member_usize(&sequence_bytes, 0)?,
        },
        top: FrameAddr::new(get_member_usize(&top_bytes, 0)?),
        read_count: 3,
        bytes_read: (3 * WORD) as u64,
    })
}

/// Bookmark `top` before walking it. Returns false if the write is unsafe or fails.
#[must_use = "cache reuse requires a confirmed bookmark write"]
pub(crate) fn write_anchor<P: ProcessMemory>(
    process: &P,
    site: AnchorSite,
    top: FrameAddr,
) -> bool {
    store_bookmark(
        process,
        site,
        top,
        "failed to update last_profiled_frame; frame cache may be stale on next sample",
    )
}

/// Clear the bookmark after a failed walk so the next sample is a forced,
/// clean miss instead of trusting state the error left half-updated.
#[must_use = "a failed clear requires disabling the frame cache"]
pub(crate) fn clear_anchor<P: ProcessMemory>(process: &P, site: AnchorSite) -> bool {
    store_bookmark(
        process,
        site,
        FrameAddr::NULL,
        "failed to reset last_profiled_frame; disabling the frame cache",
    )
}

fn store_bookmark<P: ProcessMemory>(
    process: &P,
    site: AnchorSite,
    value: FrameAddr,
    failure: &'static str,
) -> bool {
    let Ok(address) = site.field(site.offsets.frame, "frame-cache marker address") else {
        return false;
    };
    match process.write(address, &value.as_usize().to_ne_bytes()) {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(tid = %site.tid, error = %error, "{failure}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chronon_test_support::MockProcess;

    fn site(frame: usize, sequence: usize) -> AnchorSite {
        AnchorSite {
            tstate: ThreadStateAddr::new(0x1_000),
            offsets: AnchorOffsets {
                frame: StructOffset::new(frame),
                sequence: StructOffset::new(sequence),
            },
            tid: NativeThreadId::try_from(1_u64).expect("nonzero tid"),
        }
    }

    #[test]
    fn read_observes_sequence_change_and_top() {
        let process = MockProcess::new(1);
        // One contiguous tstate region: anchor pair at +0x20, top at +0x40.
        process.set_value(0x1_020, [0x2_000_usize, 17, 0, 0, 0x3_000]);
        let site = site(0x20, 0x20 + WORD);
        let top_offset = StructOffset::new(0x40);

        let original = read_anchor_and_top(&process, site, top_offset).expect("read original");
        process.set_value(0x1_020, [0x2_000_usize, 18, 0, 0, 0x3_000]);
        let changed = read_anchor_and_top(&process, site, top_offset).expect("read changed");

        assert_eq!(
            original.anchor,
            FrameCacheAnchor {
                frame: FrameAddr::new(0x2_000),
                sequence: 17,
            }
        );
        assert_eq!(original.top, FrameAddr::new(0x3_000));
        assert_eq!(original.read_count, 1);
        assert_eq!(original.bytes_read, 5 * WORD as u64);
        assert_eq!(changed.anchor.sequence, 18);
    }

    /// Fields more than WINDOW bytes apart: the three-iovec fallback.
    #[test]
    fn read_supports_split_offsets() {
        let process = MockProcess::new(1);
        process.set_value(0x1_020, 0x2_000_usize);
        process.set_value(0x1_080, 17_usize);
        process.set_value(0x1_100, 0x3_000_usize);

        let read = read_anchor_and_top(&process, site(0x20, 0x80), StructOffset::new(0x100))
            .expect("read split anchor");

        assert_eq!(
            read.anchor,
            FrameCacheAnchor {
                frame: FrameAddr::new(0x2_000),
                sequence: 17,
            }
        );
        assert_eq!(read.top, FrameAddr::new(0x3_000));
        assert_eq!(read.read_count, 3);
        assert_eq!(read.bytes_read, (3 * WORD) as u64);
    }

    #[test]
    fn read_rejects_offset_overflow() {
        let process = MockProcess::new(1);
        let result = read_anchor_and_top(&process, site(usize::MAX, 0), StructOffset::new(0));

        assert!(matches!(
            result,
            Err(Error::IntegerOverflow("frame-cache gate window"))
        ));
    }

    #[test]
    fn writes_only_change_the_frame_word() {
        let process = MockProcess::new(1);
        process.set_value(0x1_020, [0x2_000_usize, 17, 0, 0, 0x3_000]);
        let top_offset = StructOffset::new(0x40);
        let site = site(0x20, 0x20 + WORD);
        assert!(write_anchor(&process, site, FrameAddr::new(0x4_000)));
        let read = read_anchor_and_top(&process, site, top_offset).expect("read");
        assert_eq!(read.anchor.frame, FrameAddr::new(0x4_000));
        assert!(clear_anchor(&process, site));
        let read = read_anchor_and_top(&process, site, top_offset).expect("read");
        assert_eq!(read.anchor.frame, FrameAddr::NULL);
        assert_eq!(read.anchor.sequence, 17, "only the frame word is written");
    }
}
