//! Bounded argument reads for sampled interpreter frames.

use super::{FrameVariables, LocalsReader, ValuePolicy, MAX_LOCALS};
use crate::objects::capture::{CaptureBudget, CaptureLimits, CaptureMemory};
use crate::objects::remote::{RemoteCodeObject, RemoteInterpreterFrame};
use crate::offsets::PyDebugOffsets;
use crate::{CodeObjectAddr, FrameAddr, Result};
use chronon_process::ProcessMemory;

impl LocalsReader {
    /// Read only argument slots within one shared capture allowance.
    pub fn read_arguments<P: ProcessMemory>(
        handle: &P,
        offsets: &PyDebugOffsets,
        frame_addr: FrameAddr,
        code_addr: CodeObjectAddr,
    ) -> Result<FrameVariables> {
        ensure_frame_code(handle, offsets, frame_addr, code_addr)?;
        let frame = RemoteInterpreterFrame::read(handle, frame_addr, offsets)?;
        let code = RemoteCodeObject::read(handle, code_addr, offsets)?;
        let nonnegative = |value: i32| {
            usize::try_from(value)
                .map_err(|_| crate::Error::InvalidData("negative code argument count".into()))
        };
        let flags = code.locals_flags()?;
        let count = nonnegative(code.argcount()?)?
            .checked_add(nonnegative(code.kwonlyargcount()?)?)
            .and_then(|count| {
                count.checked_add(
                    usize::from(flags & super::CO_VARARGS != 0)
                        + usize::from(flags & super::CO_VARKEYWORDS != 0),
                )
            })
            .ok_or_else(|| crate::Error::InvalidData("code argument count overflow".into()))?;
        if count > MAX_LOCALS {
            return Err(crate::Error::InvalidData(
                "excessive code argument count".into(),
            ));
        }
        if count == 0 {
            ensure_frame_code(handle, offsets, frame_addr, code_addr)?;
            return Ok(FrameVariables::default());
        }
        let limits = CaptureLimits {
            work: 1 << 20,
            storage: 1 << 20,
            occurrences: 4096,
        };
        let budget = CaptureBudget::new(limits);
        let memory = CaptureMemory::new(handle, &budget);
        let variables = Self::default().capture_frame(
            &memory,
            offsets,
            &frame,
            frame_addr,
            ValuePolicy::for_arguments(),
            &budget,
        )?;
        ensure_frame_code(handle, offsets, frame_addr, code_addr)?;
        Ok(variables)
    }
}

// A nonblocking target can return from a frame and reuse its storage while
// arguments are being read. Never attach another callable's values to the
// code object seen by the stack walker.
fn ensure_frame_code<P: ProcessMemory>(
    handle: &P,
    offsets: &PyDebugOffsets,
    frame_addr: FrameAddr,
    code_addr: CodeObjectAddr,
) -> Result<()> {
    let frame = RemoteInterpreterFrame::read(handle, frame_addr, offsets)?;
    if frame.executable()? != code_addr {
        return Err(crate::Error::InvalidData(
            "frame changed during argument capture".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chronon_process::{RemoteAddress, StructOffset};
    use chronon_test_support::MockProcess;

    const FRAME_ADDR: FrameAddr = FrameAddr::new(0x1000);
    const CODE_ADDR: CodeObjectAddr = CodeObjectAddr::new(0x2000);

    fn seed_frame(memory: &MockProcess, executable: CodeObjectAddr) {
        let mut frame = [0u8; crate::constants::SIZEOF_INTERP_FRAME];
        frame[..size_of::<usize>()].copy_from_slice(&executable.as_usize().to_ne_bytes());
        memory.set_memory(FRAME_ADDR.as_usize(), &frame);
    }

    #[test]
    fn argument_capture_rejects_a_frame_reused_for_another_callable() {
        let mut offsets = crate::offsets::test_offsets();
        offsets.interpreter_frame.executable = StructOffset::new(0);
        offsets.code_object.argcount = StructOffset::new(4);
        offsets.code_object.firstlineno = StructOffset::new(20);
        let memory = MockProcess::new(1);
        seed_frame(&memory, CodeObjectAddr::new(0x3000));
        memory.set_memory(
            CODE_ADDR.as_usize(),
            &[0; crate::constants::SIZEOF_CODE_OBJ],
        );

        let result = LocalsReader::read_arguments(&memory, &offsets, FRAME_ADDR, CODE_ADDR);
        assert!(
            matches!(result, Err(crate::Error::InvalidData(ref message)) if message == "frame changed during argument capture"),
            "{result:?}"
        );
    }
    #[test]
    fn argument_capture_detects_frame_reuse_during_metadata_reads() {
        struct ReusedFrame(MockProcess);
        impl ProcessMemory for ReusedFrame {
            fn read(&self, addr: RemoteAddress, buf: &mut [u8]) -> chronon_process::Result<()> {
                self.0.read(addr, buf)?;
                if addr == CODE_ADDR.as_remote() {
                    self.0.write(
                        FRAME_ADDR.as_remote(),
                        &CodeObjectAddr::new(0x3000).as_usize().to_ne_bytes(),
                    )?;
                }
                Ok(())
            }
            fn write(&self, addr: RemoteAddress, data: &[u8]) -> chronon_process::Result<()> {
                self.0.write(addr, data)
            }
            fn pid(&self) -> chronon_process::Pid {
                self.0.pid()
            }
            #[cfg(target_os = "macos")]
            fn task(&self) -> mach2::mach_types::task_t {
                self.0.task()
            }
        }
        let mut offsets = crate::offsets::test_offsets();
        offsets.interpreter_frame.executable = StructOffset::new(0);
        offsets.code_object.argcount = StructOffset::new(4);
        offsets.code_object.firstlineno = StructOffset::new(20);
        let memory = ReusedFrame(MockProcess::new(1));
        seed_frame(&memory.0, CODE_ADDR);
        memory.0.set_memory(
            CODE_ADDR.as_usize(),
            &[0; crate::constants::SIZEOF_CODE_OBJ],
        );

        let result = LocalsReader::read_arguments(&memory, &offsets, FRAME_ADDR, CODE_ADDR);
        assert!(
            matches!(result, Err(crate::Error::InvalidData(ref message)) if message == "frame changed during argument capture"),
            "{result:?}"
        );
    }

    #[test]
    fn argument_capture_rejects_excessive_argument_counts() {
        let mut offsets = crate::offsets::test_offsets();
        offsets.interpreter_frame.executable = StructOffset::new(0);
        offsets.code_object.argcount = StructOffset::new(size_of::<i32>());
        offsets.code_object.firstlineno = StructOffset::new(5 * size_of::<i32>());
        let memory = MockProcess::new(1);
        seed_frame(&memory, CODE_ADDR);
        let mut code = [0u8; crate::constants::SIZEOF_CODE_OBJ];
        let arg_offset = offsets.code_object.argcount.as_usize();
        code[arg_offset..arg_offset + size_of::<i32>()].copy_from_slice(&1025i32.to_ne_bytes());
        memory.set_memory(CODE_ADDR.as_usize(), &code);

        let result = LocalsReader::read_arguments(&memory, &offsets, FRAME_ADDR, CODE_ADDR);
        assert!(
            matches!(result, Err(crate::Error::InvalidData(ref message)) if message == "excessive code argument count"),
            "{result:?}"
        );
    }
}
