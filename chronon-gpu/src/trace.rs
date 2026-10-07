//! Decoder for the binary trace written by `shim/chronon_cupti.c`.
//!
//! Layout is little endian. A 32 byte header (`CHRGPU01` magic, pid,
//! CLOCK_REALTIME ns, CLOCK_MONOTONIC ns taken at the same instant) is
//! followed by fixed size 56 byte records. String records carry their
//! payload inline after the record, padded to 8 bytes.
//!
//! [`RecordDecoder`] works on a growing byte stream so it can follow a
//! file the shim is still writing.

use std::collections::HashMap;
use std::sync::Arc;

pub const MAGIC: &[u8; 8] = b"CHRGPU01";
const HEADER_LEN: usize = 32;
const RECORD_LEN: usize = 56;

#[derive(Debug, thiserror::Error)]
pub enum TraceError {
    #[error("gpu trace has bad magic {0:?}")]
    BadMagic([u8; 8]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyKind {
    Unknown,
    HostToDevice,
    DeviceToHost,
    DeviceToDevice,
    HostToHost,
    PeerToPeer,
    Array,
}

impl CopyKind {
    fn from_cupti(v: u8) -> Self {
        match v {
            1 => Self::HostToDevice,
            2 => Self::DeviceToHost,
            3..=7 => Self::Array,
            8 => Self::DeviceToDevice,
            9 => Self::HostToHost,
            10 => Self::PeerToPeer,
            _ => Self::Unknown,
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::HostToDevice => "memcpy HtoD",
            Self::DeviceToHost => "memcpy DtoH",
            Self::DeviceToDevice => "memcpy DtoD",
            Self::HostToHost => "memcpy HtoH",
            Self::PeerToPeer => "memcpy PtoP",
            Self::Array => "memcpy array",
            Self::Unknown => "memcpy",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub pid: u64,
}

/// One unit of GPU work with a start/end pair on the device timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuActivity {
    pub kind: ActivityKind,
    pub device: u32,
    pub context: u32,
    pub stream: u32,
    pub correlation: u32,
    pub start_ns: u64,
    pub end_ns: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivityKind {
    Kernel { name: Arc<str> },
    Memcpy { copy: CopyKind, bytes: u64 },
    Memset { bytes: u64 },
}

/// A host-side CUDA launch call. `correlation` links it to the device
/// activity it enqueued, `thread` is the Linux tid that made the call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiCall {
    pub correlation: u32,
    pub thread: u32,
    pub start_ns: u64,
    pub end_ns: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    Header(Header),
    Activity(GpuActivity),
    Api(ApiCall),
    /// The shim reporting where CUPTI came from, or why it is missing.
    Status {
        error: bool,
        message: String,
    },
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// CUPTI reports kernels by mangled symbol. Template-heavy names (cutlass,
/// flash attention) demangle to several hundred characters, so the
/// parameter list is dropped and only the function path is kept.
#[must_use]
pub fn demangle(name: &str) -> String {
    let Ok(symbol) = cpp_demangle::Symbol::new(name) else {
        return name.to_owned();
    };
    let options = cpp_demangle::DemangleOptions::new()
        .no_params()
        .no_return_type();
    symbol
        .demangle_with_options(&options)
        .unwrap_or_else(|_| name.to_owned())
}

/// Incremental decoder. Feed it bytes as they arrive; it keeps whatever
/// trailing partial record the shim has not finished writing yet.
#[derive(Default)]
pub struct RecordDecoder {
    pending: Vec<u8>,
    header_seen: bool,
    names: HashMap<u32, Arc<str>>,
}

impl RecordDecoder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends `bytes` and decodes every complete record.
    ///
    /// # Errors
    /// Returns an error if the stream does not start with the magic.
    pub fn feed(&mut self, bytes: &[u8], mut emit: impl FnMut(Record)) -> Result<(), TraceError> {
        self.pending.extend_from_slice(bytes);
        let mut off = 0;
        if !self.header_seen {
            if self.pending.len() < HEADER_LEN {
                return Ok(());
            }
            if &self.pending[..8] != MAGIC {
                return Err(TraceError::BadMagic(self.pending[..8].try_into().unwrap()));
            }
            emit(Record::Header(Header {
                pid: u64_at(&self.pending, 8),
            }));
            self.header_seen = true;
            off = HEADER_LEN;
        }
        while off + RECORD_LEN <= self.pending.len() {
            let r = &self.pending[off..off + RECORD_LEN];
            let kind = r[0];
            let copy_kind = r[1];
            let device = u32_at(r, 4);
            let context = u32_at(r, 8);
            let stream = u32_at(r, 12);
            let correlation = u32_at(r, 16);
            let thread = u32_at(r, 20);
            let start_ns = u64_at(r, 24);
            let end_ns = u64_at(r, 32);
            let bytes_field = u64_at(r, 40);
            let name_id = u32_at(r, 48);
            if kind == 6 || kind == 8 {
                let len = usize::try_from(bytes_field).unwrap_or(usize::MAX);
                let padded = len.div_ceil(8).saturating_mul(8);
                let Some(end) = (off + RECORD_LEN).checked_add(padded) else {
                    break;
                };
                if end > self.pending.len() {
                    break;
                }
                let payload = &self.pending[off + RECORD_LEN..off + RECORD_LEN + len];
                if kind == 8 {
                    emit(Record::Status {
                        error: copy_kind != 0,
                        message: String::from_utf8_lossy(payload).into_owned(),
                    });
                    off = end;
                    continue;
                }
                // Interned once per process, so demangling here costs
                // nothing per kernel record.
                let name = demangle(&String::from_utf8_lossy(payload));
                self.names.insert(name_id, Arc::from(name));
                off = end;
                continue;
            }
            off += RECORD_LEN;
            let record = match kind {
                1..=3 => {
                    let kind = match kind {
                        1 => ActivityKind::Kernel {
                            name: self
                                .names
                                .get(&name_id)
                                .cloned()
                                .unwrap_or_else(|| Arc::from("<unknown kernel>")),
                        },
                        2 => ActivityKind::Memcpy {
                            copy: CopyKind::from_cupti(copy_kind),
                            bytes: bytes_field,
                        },
                        _ => ActivityKind::Memset { bytes: bytes_field },
                    };
                    Record::Activity(GpuActivity {
                        kind,
                        device,
                        context,
                        stream,
                        correlation,
                        start_ns,
                        end_ns,
                    })
                }
                4 => Record::Api(ApiCall {
                    correlation,
                    thread,
                    start_ns,
                    end_ns,
                }),
                _ => continue,
            };
            emit(record);
        }
        self.pending.drain(..off);
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    pub(crate) fn header(pid: u64) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&pid.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 16]);
        bytes
    }

    pub(crate) fn record(kind: u8, fields: impl FnOnce(&mut [u8; RECORD_LEN])) -> Vec<u8> {
        let mut r = [0u8; RECORD_LEN];
        r[0] = kind;
        fields(&mut r);
        r.to_vec()
    }

    pub(crate) fn string_record(id: u32, name: &str) -> Vec<u8> {
        let mut bytes = record(6, |r| {
            r[40..48].copy_from_slice(&(name.len() as u64).to_le_bytes());
            r[48..52].copy_from_slice(&id.to_le_bytes());
        });
        bytes.extend_from_slice(name.as_bytes());
        bytes.resize(bytes.len().div_ceil(8) * 8, 0);
        bytes
    }

    pub(crate) fn kernel_record(
        name_id: u32,
        stream: u32,
        corr: u32,
        start: u64,
        end: u64,
    ) -> Vec<u8> {
        record(1, |r| {
            r[12..16].copy_from_slice(&stream.to_le_bytes());
            r[16..20].copy_from_slice(&corr.to_le_bytes());
            r[24..32].copy_from_slice(&start.to_le_bytes());
            r[32..40].copy_from_slice(&end.to_le_bytes());
            r[48..52].copy_from_slice(&name_id.to_le_bytes());
        })
    }

    pub(crate) fn api_record(corr: u32, tid: u32, start: u64, end: u64) -> Vec<u8> {
        record(4, |r| {
            r[16..20].copy_from_slice(&corr.to_le_bytes());
            r[20..24].copy_from_slice(&tid.to_le_bytes());
            r[24..32].copy_from_slice(&start.to_le_bytes());
            r[32..40].copy_from_slice(&end.to_le_bytes());
        })
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;

    fn decode(bytes: &[u8]) -> Vec<Record> {
        let mut records = Vec::new();
        RecordDecoder::new()
            .feed(bytes, |r| records.push(r))
            .unwrap();
        records
    }

    #[test]
    fn decodes_kernel_with_interned_demangled_name() {
        let mut bytes = header(42);
        bytes.extend(string_record(
            7,
            "_ZN7cutlass7Kernel2I43cutlass_80_simt_sgemm_128x128_8x4_nn_align1EEvNT_6ParamsE",
        ));
        bytes.extend(kernel_record(7, 9, 3, 10, 20));
        // Trailing partial record must be ignored.
        bytes.extend_from_slice(&[1, 2, 3]);
        let records = decode(&bytes);
        assert_eq!(records.len(), 2);
        assert!(matches!(records[0], Record::Header(Header { pid: 42 })));
        let Record::Activity(a) = &records[1] else {
            panic!("activity");
        };
        assert_eq!((a.stream, a.start_ns, a.end_ns), (9, 10, 20));
        assert_eq!(
            a.kind,
            ActivityKind::Kernel {
                name: Arc::from("cutlass::Kernel2<cutlass_80_simt_sgemm_128x128_8x4_nn_align1>")
            }
        );
    }

    #[test]
    fn status_records_carry_their_message() {
        let mut bytes = header(1);
        let mut status = record(8, |r| {
            r[1] = 1;
            r[40..48].copy_from_slice(&5u64.to_le_bytes());
        });
        status.extend_from_slice(b"oops!");
        status.resize(status.len().div_ceil(8) * 8, 0);
        bytes.extend(status);
        bytes.extend(string_record(1, "k"));
        bytes.extend(kernel_record(1, 2, 5, 10, 20));
        let records = decode(&bytes);
        assert!(matches!(
            &records[1],
            Record::Status { error: true, message } if message == "oops!"
        ));
        assert!(matches!(records[2], Record::Activity(_)));
    }

    #[test]
    fn decoder_survives_arbitrary_chunking() {
        let mut bytes = header(1);
        bytes.extend(string_record(1, "kern"));
        bytes.extend(api_record(5, 77, 100, 110));
        bytes.extend(kernel_record(1, 2, 5, 200, 300));
        for chunk in [1usize, 7, 13, 64] {
            let mut decoder = RecordDecoder::new();
            let mut records = Vec::new();
            for piece in bytes.chunks(chunk) {
                decoder.feed(piece, |r| records.push(r)).unwrap();
            }
            assert_eq!(records.len(), 3, "chunk size {chunk}");
            assert!(matches!(
                records[1],
                Record::Api(ApiCall { thread: 77, .. })
            ));
            assert!(matches!(&records[2], Record::Activity(a) if a.correlation == 5));
        }
    }

    #[test]
    fn rejects_bad_magic() {
        let bytes = [0u8; 40];
        assert!(matches!(
            RecordDecoder::new().feed(&bytes, |_| {}),
            Err(TraceError::BadMagic(_))
        ));
    }
}
