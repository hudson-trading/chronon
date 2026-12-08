//! One JSON line per process. Frames are serialized one at a time.

use std::collections::HashMap;
use std::io::{self, Write};

use chronon::{FrameRef, NativeThreadId};
use chronon_formats::opcodes;
use chronon_process::NativeOffsetOrigin;
use chronon_unwind::{DumpInterpreterResult, DumpThreadStopIssue, ThreadInfo};
use serde::{Serialize, Serializer};

use crate::cli::formatter::DisplayFilters;
use crate::cli::PythonVersion;

use super::render::{
    display_filters, dump_thread_sort_key, primary_thread_id_for_pid, visible_frames,
};
use super::DumpOptions;

#[derive(Serialize)]
pub(super) struct DumpMeta<'a> {
    pub(super) command_line: Option<&'a str>,
    pub(super) pid: Option<i32>,
    pub(super) complete: bool,
}

#[derive(Serialize)]
struct Process<'a> {
    version: u32,
    #[serde(flatten)]
    meta: DumpMeta<'a>,
    python_version: Option<String>,
    interpreters: Vec<Interpreter<'a>>,
}

#[derive(Serialize)]
struct Interpreter<'a> {
    interpreter_id: Option<i64>,
    threads: Vec<Thread<'a>>,
}

#[derive(Serialize)]
struct Thread<'a> {
    thread_id: u64,
    status: Vec<String>,
    syscall: Option<&'a str>,
    incomplete_reason: Option<String>,
    native_frames_unavailable: Option<&'static str>,
    frames: Frames<'a>,
}

struct Frames<'a> {
    info: &'a ThreadInfo,
    filters: DisplayFilters,
    version: Option<PythonVersion>,
    opcodes: bool,
}

impl Serialize for Frames<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let frames = visible_frames(&self.info.stack, None, self.filters);
        serializer
            .collect_seq(frames.map(|(frame, _)| frame_json(frame, self.version, self.opcodes)))
    }
}

/// Sort threads for display and write one JSON line. A write error can leave a partial line.
pub(super) fn write_dump(
    out: &mut impl Write,
    results: &mut [DumpInterpreterResult],
    meta: DumpMeta<'_>,
    opts: &DumpOptions,
    version: Option<PythonVersion>,
    syscalls: Option<&HashMap<NativeThreadId, String>>,
) -> io::Result<()> {
    let filters = display_filters(opts);
    let primary = meta.pid.and_then(primary_thread_id_for_pid);
    let mut interpreters = Vec::with_capacity(results.len());
    for interpreter in results {
        interpreter.threads.sort_by_key(|t| {
            dump_thread_sort_key(t.thread_info.status, t.thread_info.thread_id, primary)
        });
        let threads = interpreter
            .threads
            .iter()
            .map(|t| {
                let info = &t.thread_info;
                Thread {
                    thread_id: info.thread_id.as_u64(),
                    status: info
                        .status
                        .iter_names()
                        .map(|(name, _)| name.to_ascii_lowercase())
                        .collect(),
                    syscall: syscalls
                        .and_then(|s| s.get(&info.thread_id))
                        .map(String::as_str),
                    incomplete_reason: info.incomplete_reason.map(|reason| reason.to_string()),
                    native_frames_unavailable: t.stop_issue.filter(|_| opts.capture.native()).map(
                        |issue| match issue {
                            DumpThreadStopIssue::Pending => "not_stopped",
                            DumpThreadStopIssue::UninterruptibleSleep => "uninterruptible_sleep",
                        },
                    ),
                    frames: Frames {
                        info,
                        filters,
                        version,
                        opcodes: opts.capture.opcodes(),
                    },
                }
            })
            .collect();
        // The engine groups threads without a known interpreter under -1.
        interpreters.push(Interpreter {
            interpreter_id: (interpreter.interpreter_id >= 0).then_some(interpreter.interpreter_id),
            threads,
        });
    }
    let process = Process {
        version: 1,
        meta,
        python_version: version.map(|v| v.to_string()),
        interpreters,
    };
    serde_json::to_writer(&mut *out, &process)?;
    writeln!(out)
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Frame<'a> {
    Python {
        function: &'a str,
        file: Option<&'a str>,
        line: Option<i32>,
        end_line: Option<i32>,
        column: Option<i32>,
        end_column: Option<i32>,
        #[serde(flatten)]
        opcodes: Option<Opcode>,
    },
    Native {
        function: Option<&'a str>,
        module: Option<&'a str>,
        offset: Option<u64>,
        offset_origin: Option<&'static str>,
        pc: String,
        file: Option<&'a str>,
        line: Option<u32>,
        column: Option<u32>,
    },
}

#[derive(Serialize)]
struct Opcode {
    opcode: Option<u8>,
    opcode_name: Option<&'static str>,
}

fn frame_json<'a>(frame: FrameRef<'a>, version: Option<PythonVersion>, opcodes: bool) -> Frame<'a> {
    match frame {
        FrameRef::Python(p) => {
            let loc = &p.location;
            let file = (!p.is_synthetic()).then_some(p.file_name.as_ref());
            Frame::Python {
                function: &p.func_name,
                file,
                line: loc.line(),
                end_line: loc.end_line(),
                column: loc.column(),
                end_column: loc.end_column(),
                opcodes: (opcodes && file.is_some()).then(|| Opcode {
                    opcode: p.opcode,
                    opcode_name: version
                        .zip(p.opcode)
                        .and_then(|(v, op)| opcodes::opcode_name(v.major, v.minor, op)),
                }),
            }
        }
        FrameRef::Native(n) => {
            let symbol = n.symbol();
            let (offset, origin) = n.offset_with_origin().unzip();
            Frame::Native {
                function: symbol.map(|s| s.name.as_ref()),
                module: n.module_name(),
                offset,
                offset_origin: origin.map(|origin| match origin {
                    NativeOffsetOrigin::Module => "module",
                    NativeOffsetOrigin::Function => "function",
                }),
                pc: format!("0x{:x}", n.pc),
                file: symbol.and_then(|s| s.file()),
                line: symbol.and_then(|s| s.line()),
                column: symbol.and_then(|s| s.column()),
            }
        }
    }
}
