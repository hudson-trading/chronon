//! Gecko sample spool state.

use std::io::{self, Read, Write};

use super::state::ThreadState;
use super::thread::ThreadData as InternalThreadData;
use super::{SampleRun, StackIdx, ThreadKey, ThreadStatus};
use crate::collectors::spool::{
    read_i32, read_u32, read_u64, read_u64_opt, SpoolDir, SpoolRecord, ThreadSpool,
};

// Limit pending offsets to 4 KiB per thread, even during a long sleep.
const MAX_OFFSETS: usize = 1024;

/// One stack and its times. Only a deferred run lacks individual timestamps.
#[derive(Default)]
pub(super) struct SampleRecord {
    pub(super) stack_idx: Option<StackIdx>,
    times: SampleTimes,
}

enum SampleTimes {
    Observed { first_us: u64, offsets: Vec<u32> },
    Deferred(SampleRun),
}

impl Default for SampleTimes {
    fn default() -> Self {
        Self::Observed {
            first_us: 0,
            offsets: Vec::new(),
        }
    }
}

impl SampleRecord {
    // Keep the allocation when a stack change or a full block starts a new record.
    fn take_offsets(&mut self) -> Vec<u32> {
        match &mut self.times {
            SampleTimes::Observed { offsets, .. } => {
                offsets.clear();
                std::mem::take(offsets)
            }
            SampleTimes::Deferred(_) => Vec::new(),
        }
    }

    fn append(&mut self, stack_idx: Option<StackIdx>, timestamp_us: u64) -> bool {
        let SampleTimes::Observed { first_us, offsets } = &mut self.times else {
            return false;
        };
        if self.stack_idx != stack_idx || offsets.len() == MAX_OFFSETS {
            return false;
        }
        let Some(offset) = timestamp_us
            .checked_sub(*first_us)
            .and_then(|us| u32::try_from(us).ok())
        else {
            return false;
        };
        offsets.push(offset);
        true
    }

    pub(super) fn count(&self) -> u64 {
        match &self.times {
            SampleTimes::Observed { offsets, .. } => offsets.len() as u64 + 1,
            SampleTimes::Deferred(run) => run.count,
        }
    }

    pub(super) fn timestamps(&self) -> impl Iterator<Item = u64> + '_ {
        (0..self.count()).map(|index| match &self.times {
            SampleTimes::Observed { first_us, offsets } => {
                if index == 0 {
                    *first_us
                } else {
                    first_us.saturating_add(u64::from(offsets[index as usize - 1]))
                }
            }
            // A backward clock step has zero duration, but the actual end
            // still sets the baseline for the next sample.
            SampleTimes::Deferred(run) if index + 1 == run.count => run.last_timestamp_us,
            SampleTimes::Deferred(run) => run.timestamp_at(index),
        })
    }
}

impl SpoolRecord for SampleRecord {
    const MAGIC: &'static [u8] = b"CHGTSPL5";
    const INVALID_MAGIC: &'static str = "invalid gecko thread spool header";

    fn write_to<W: Write>(&self, writer: &mut W) -> io::Result<()> {
        let stack = match self.stack_idx {
            Some(stack_idx) => i32::try_from(u32::from(stack_idx)).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "stack index exceeds i32::MAX")
            })?,
            None => -1,
        };
        // A zero observed count introduces a deferred run.
        let (first_us, count) = match &self.times {
            SampleTimes::Observed { first_us, offsets } => (*first_us, offsets.len() as u32 + 1),
            SampleTimes::Deferred(run) => (run.first_timestamp_us, 0),
        };
        writer.write_all(&first_us.to_le_bytes())?;
        writer.write_all(&stack.to_le_bytes())?;
        writer.write_all(&count.to_le_bytes())?;
        match &self.times {
            SampleTimes::Observed { offsets, .. } => {
                for offset in offsets {
                    writer.write_all(&offset.to_le_bytes())?;
                }
            }
            SampleTimes::Deferred(run) => {
                writer.write_all(&run.last_timestamp_us.to_le_bytes())?;
                writer.write_all(&run.count.to_le_bytes())?;
            }
        }
        Ok(())
    }

    fn read_from<R: Read>(reader: &mut R, record: &mut Self) -> io::Result<bool> {
        let Some(first_us) = read_u64_opt(reader, "truncated gecko thread spool record (u64)")?
        else {
            return Ok(false);
        };
        record.stack_idx = match read_i32(reader)? {
            -1 => None,
            value if value >= 0 => Some(StackIdx(value as u32)),
            value => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid Gecko stack index sentinel {value}"),
                ));
            }
        };
        let count = read_u32(reader)? as usize;
        if count == 0 {
            let last_timestamp_us = read_u64(reader)?;
            let count = read_u64(reader)?;
            if count < 2 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid Gecko sample run",
                ));
            }
            record.times = SampleTimes::Deferred(SampleRun {
                first_timestamp_us: first_us,
                last_timestamp_us,
                count,
                status: ThreadStatus::empty(),
            });
        } else {
            if count - 1 > MAX_OFFSETS {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "oversized Gecko sample block",
                ));
            }
            let mut offsets = record.take_offsets();
            for _ in 1..count {
                offsets.push(read_u32(reader)?);
            }
            record.times = SampleTimes::Observed { first_us, offsets };
        }
        Ok(true)
    }
}

/// Per-thread sample spool, interval state, and Gecko tables.
pub(super) struct GeckoThread {
    pub(super) data: InternalThreadData,
    pub(super) spool: Option<ThreadSpool<SampleRecord>>,
    pub(super) state: ThreadState,
}

impl GeckoThread {
    pub(super) fn new(pid: i32, tid: u64, is_main: bool) -> Self {
        Self {
            data: InternalThreadData::new(pid, tid, is_main),
            spool: None,
            state: ThreadState::default(),
        }
    }

    pub(super) fn push_run(
        &mut self,
        spool_dir: &SpoolDir,
        thread_key: ThreadKey,
        run: SampleRun,
        stack_idx: Option<StackIdx>,
    ) -> io::Result<()> {
        let spool = match &mut self.spool {
            Some(spool) => spool,
            None => self
                .spool
                .insert(spool_dir.create_spool(format!("{thread_key}.samples"))?),
        };
        if run.count == 1
            && spool.coalesce_pending_with(|pending| {
                pending.append(stack_idx, run.first_timestamp_us)
            })?
        {
            return Ok(());
        }
        spool.replace_pending_with(|previous| {
            let mut record = previous.unwrap_or_default();
            record.stack_idx = stack_idx;
            if run.count == 1 {
                record.times = SampleTimes::Observed {
                    first_us: run.first_timestamp_us,
                    offsets: record.take_offsets(),
                };
            } else {
                record.times = SampleTimes::Deferred(run);
            }
            record
        })
    }
}
