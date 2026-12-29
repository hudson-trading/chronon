//! Gecko sample spool state.

use std::io::{self, Read, Write};

use super::state::ThreadState;
use super::thread::ThreadData as InternalThreadData;
use super::{StackIdx, ThreadKey};
use crate::collectors::spool::{
    read_i32, read_u64, read_u64_opt, SpoolDir, SpoolRecord, ThreadSpool,
};

const GECKO_THREAD_SPOOL_MAGIC: &[u8] = b"CHGTSPL4";

/// A single sample record, used both as in-flight pending state and as
/// deserialized spool data.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct SampleRecord {
    // Delta from the previous record's last sample to this record's first
    // sample.
    delta_us: u64,
    span_us: u64,
    pub(super) stack_idx: Option<StackIdx>,
    count: u64,
}

impl SampleRecord {
    fn extend(&mut self, delta_us: u64, count: u64) {
        debug_assert!(count > 0);
        self.span_us = self.span_us.saturating_add(delta_us);
        self.count = self.count.saturating_add(count);
    }

    /// Yield the timestamp delta in microseconds for every logical sample.
    ///
    /// Runs from `collect_run` store only their first timestamp, span, and
    /// count. Their logical timestamps are evenly spaced between the endpoints,
    /// matching `SampleRun::timestamp_at`.
    pub(super) fn rows(&self) -> impl Iterator<Item = u64> {
        let count = self.count;
        let delta_us = self.delta_us;
        let span_us = self.span_us;
        let mut previous_offset_us = 0u64;
        (0..count).map(move |index| {
            if index == 0 {
                return delta_us;
            }
            let steps = count - 1;
            let offset_us =
                u64::try_from(u128::from(span_us) * u128::from(index) / u128::from(steps))
                    .unwrap_or(span_us);
            let delta_us = offset_us.saturating_sub(previous_offset_us);
            previous_offset_us = offset_us;
            delta_us
        })
    }
}

impl SpoolRecord for SampleRecord {
    const MAGIC: &'static [u8] = GECKO_THREAD_SPOOL_MAGIC;
    const INVALID_MAGIC: &'static str = "invalid gecko thread spool header";

    fn write_to<W: Write>(&self, writer: &mut W) -> io::Result<()> {
        let stack = match self.stack_idx {
            Some(stack_idx) => i32::try_from(u32::from(stack_idx)).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "stack index exceeds i32::MAX")
            })?,
            None => -1,
        };
        writer.write_all(&self.delta_us.to_le_bytes())?;
        writer.write_all(&stack.to_le_bytes())?;
        writer.write_all(&self.count.to_le_bytes())?;
        if self.count > 1 {
            writer.write_all(&self.span_us.to_le_bytes())?;
        }
        Ok(())
    }

    fn read_from<R: Read>(reader: &mut R, record: &mut Self) -> io::Result<bool> {
        let Some(delta_us) = read_u64_opt(reader, "truncated gecko thread spool record (u64)")?
        else {
            return Ok(false);
        };
        record.delta_us = delta_us;
        record.stack_idx = match read_i32(reader)? {
            -1 => None,
            value if value >= 0 => Some(StackIdx(u32::try_from(value).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "Gecko stack index exceeds u32")
            })?)),
            value => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid Gecko stack index sentinel {value}"),
                ));
            }
        };
        record.count = read_u64(reader)?;
        record.span_us = match record.count {
            0 => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "empty Gecko sample run",
                ))
            }
            1 => 0,
            _ => read_u64(reader)?,
        };
        Ok(true)
    }
}

/// Per-thread sample spool, interval state, and Gecko tables.
pub(super) struct GeckoThread {
    pub(super) data: InternalThreadData,
    pub(super) spool: Option<ThreadSpool<SampleRecord>>,
    pub(super) state: ThreadState,
    pub(super) last_timestamp_us: Option<u64>,
}

impl GeckoThread {
    pub(super) fn new(pid: i32, tid: u64, is_main: bool) -> Self {
        Self {
            data: InternalThreadData::new(pid, tid, is_main),
            spool: None,
            state: ThreadState::default(),
            last_timestamp_us: None,
        }
    }

    pub(super) fn push_sample(
        &mut self,
        spool_dir: &SpoolDir,
        thread_key: ThreadKey,
        timestamp_us: u64,
        stack_idx: Option<StackIdx>,
    ) -> io::Result<()> {
        if self.spool.is_none() {
            self.spool = Some(spool_dir.create_spool(format!("{thread_key}.samples"))?);
        }

        // A backward timestamp records a zero delta but still becomes the base
        // for the next sample.
        let delta_us = self.last_timestamp_us.map_or(timestamp_us, |previous_us| {
            timestamp_us.saturating_sub(previous_us)
        });
        self.last_timestamp_us = Some(timestamp_us);
        let spool = self
            .spool
            .as_mut()
            .ok_or_else(|| io::Error::other("thread spool was not initialized"))?;
        spool.replace_pending_with(|_| SampleRecord {
            delta_us,
            span_us: 0,
            stack_idx,
            count: 1,
        })?;
        Ok(())
    }

    /// Extend the pending run without materializing its logical samples.
    ///
    /// The serializer expands the run into one timestamped row per sample.
    /// This fails once the first record has left the pending slot.
    pub(super) fn extend_last_sample(&mut self, timestamp_us: u64, count: u64) -> io::Result<()> {
        let Some(previous) = self.last_timestamp_us.replace(timestamp_us) else {
            return Err(io::Error::other("Gecko run has no first sample"));
        };
        let delta_us = timestamp_us.saturating_sub(previous);
        let spool = self
            .spool
            .as_mut()
            .ok_or_else(|| io::Error::other("thread spool was not initialized"))?;
        if spool.coalesce_pending_with(|pending| {
            pending.extend(delta_us, count);
            true
        })? {
            Ok(())
        } else {
            Err(io::Error::other("Gecko run was already flushed"))
        }
    }
}
