//! GPU activity support for chronon.
//!
//! chronon never runs code inside the profiled process, but the CUDA driver
//! will load one shared library on our behalf when `CUDA_INJECTION64_PATH`
//! is set. `shim/chronon_cupti.c` uses that hook to enable the CUPTI
//! Activity API, stream kernel, memcpy and memset records to a file, and
//! post a notice through shared memory whenever a thread launches work.
//! This crate reads both and attributes device activity to the stack
//! captured at the launch. The CLI owns the unwinder and the sampling
//! loop; everything else about `--gpu` lives here.

pub mod attributor;
pub mod capture;
pub mod clock;
pub mod notice;
pub mod tail;
pub mod trace;

pub use attributor::{GpuAttributionStats, GpuAttributor};
pub use capture::{
    capture_launch_raw, messages, remove_owned_trace_dirs, GpuAssessment, GpuCapture,
    GpuCaptureError, GpuCollectorHook, GpuSummary, LaunchCapturer, LaunchHandler, LaunchMeta,
    Preflight, RawLaunchCapture, TRACE_DIR_HANDOFF_ENV,
};
pub use clock::ClockAnchor;
pub use notice::Notice;

/// Environment the profiler sets on a child so the CUDA driver loads the shim.
pub const INJECTION_ENV: &str = "CUDA_INJECTION64_PATH";
/// Directory the shim writes `<pid>.bin` activity records into.
pub const TRACE_PATH_ENV: &str = "CHRONON_GPU_TRACE";
/// Directory the shim creates `<pid>.notice` launch rings in.
pub const SHIM_FILE_NAME: &str = "libchronon_cupti.so";
