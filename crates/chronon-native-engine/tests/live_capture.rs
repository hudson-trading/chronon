#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use chronon_native_engine::capture_contract::{CapturedThreadIdentity, ThreadCapture};
use chronon_native_engine::{LinuxLiveCapture, NativeConfig, NativeProcessing, NativeUnwinder};
use chronon_process::{LinuxProcess, NativeThreadId};
use nix::sys::ptrace;
use nix::sys::signal::Signal;
use nix::sys::wait::{waitpid, WaitPidFlag, WaitStatus};
use nix::unistd::Pid;
use std::num::NonZeroUsize;
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

struct Tracee {
    child: Option<Child>,
    pid: Pid,
}

impl Tracee {
    fn spawn(path: &Path) -> Self {
        let child = Command::new(path).spawn().expect("start capture fixture");
        let pid = Pid::from_raw(i32::try_from(child.id()).unwrap());
        Self {
            child: Some(child),
            pid,
        }
    }

    fn wait(&mut self) -> WaitStatus {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match waitpid(self.pid, Some(WaitPidFlag::WNOHANG)) {
                Ok(WaitStatus::StillAlive) => {
                    assert!(Instant::now() < deadline, "capture fixture timed out");
                    std::thread::sleep(Duration::from_millis(1));
                }
                Ok(status @ (WaitStatus::Exited(..) | WaitStatus::Signaled(..))) => {
                    // waitpid consumed the exit. Do not kill a possibly reused PID.
                    self.child.take();
                    return status;
                }
                Ok(status) => return status,
                Err(nix::errno::Errno::EINTR) => continue,
                Err(nix::errno::Errno::ECHILD) => {
                    self.child.take();
                    panic!("capture fixture exit was consumed elsewhere");
                }
                Err(error) => panic!("wait for capture fixture: {error}"),
            }
        }
    }
}

impl Drop for Tracee {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[test]
fn repeated_complete_unwinds_do_not_limit_later_snapshots() {
    let fixture_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let temp = tempfile::tempdir().unwrap();
    let executable = temp.path().join("changing-frame-chain");
    let output = Command::new("cc")
        .args([
            "-O0",
            "-fno-omit-frame-pointer",
            "-fno-asynchronous-unwind-tables",
            "-fno-unwind-tables",
            "-no-pie",
        ])
        .arg(fixture_dir.join("changing_frame_chain.c"))
        .arg(fixture_dir.join("changing_frame_chain.S"))
        .arg("-o")
        .arg(&executable)
        .output()
        .expect("compile capture fixture with cc");
    assert!(
        output.status.success(),
        "compile capture fixture: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let mut tracee = Tracee::spawn(&executable);
    let tid = NativeThreadId::try_from(tracee.pid.as_raw()).unwrap();
    let size = NonZeroUsize::new(128 * 1024).unwrap();
    let capture = LinuxLiveCapture::new(tracee.pid.as_raw(), size);
    let mut unwinder = None;
    let mut short_frame_count = 0;

    for sample in 0..5 {
        assert_eq!(
            tracee.wait(),
            WaitStatus::Stopped(tracee.pid, Signal::SIGTRAP)
        );
        let unwinder = unwinder.get_or_insert_with(|| {
            NativeUnwinder::with_process(
                LinuxProcess::without_liveness_check(tracee.pid.as_raw()),
                None,
                NativeConfig::default(),
                NativeProcessing::Deferred,
            )
            .unwrap()
        });

        // A fresh capture has no history. Both captures read the same stop.
        let control = LinuxLiveCapture::new(tracee.pid.as_raw(), size);
        let mut full = control
            .capture_inner(CapturedThreadIdentity::Native(tid))
            .unwrap();
        let expected = unwinder.unwind_captured_raw(&mut full).unwrap();
        assert!(!expected.is_truncated());

        let mut reused = capture
            .capture_inner(CapturedThreadIdentity::Native(tid))
            .unwrap();
        let actual = unwinder.unwind_captured_raw(&mut reused).unwrap();
        assert_eq!(
            actual.stop_reason(),
            expected.stop_reason(),
            "sample {sample}"
        );
        assert_eq!(actual.frames, expected.frames, "sample {sample}");
        if sample == 0 {
            short_frame_count = expected.frames.len();
        } else if sample >= 3 {
            assert!(
                expected.frames.len() > short_frame_count,
                "fixture must expose more callers at the same stack depth"
            );
        }
        capture.recycle(reused);
        ptrace::cont(tracee.pid, None).unwrap();
    }
    assert_eq!(tracee.wait(), WaitStatus::Exited(tracee.pid, 0));
}
