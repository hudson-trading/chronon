//! GPU capture for spawned targets.
//!
//! The CUDA driver loads `libchronon_cupti.so` into the child when
//! `CUDA_INJECTION64_PATH` names it. The shim streams CUPTI activity
//! records to a trace file that a tail thread follows for the whole run,
//! handing events to the collector through [`GpuAttributor`], and posts a
//! notice for every launch that the sampling thread answers with a capture
//! of the launching thread's stack.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use chronon_formats::collectors::GpuEvent;

use crate::attributor::GpuAttributionStats;
use crate::clock::ClockAnchor;
use crate::notice::{Notice, NoticeRing};
use crate::tail::TailStats;
use crate::{INJECTION_ENV, SHIM_FILE_NAME, TRACE_PATH_ENV};

/// Overrides where the shim is looked for.
pub const SHIM_ENV: &str = "CHRONON_CUPTI_SHIM";
/// Directory of per-pid trace files a `--gpu` parent hands to the
/// profilers of its target's children.
pub const TRACE_DIR_HANDOFF_ENV: &str = "CHRONON_GPU_TRACE_DIR";

/// Explicit CUPTI library the shim should load, mirrored by the preflight.
pub const CUPTI_LIB_ENV: &str = "CHRONON_CUPTI_LIB";
const CUPTI_SONAME: &str = "libcupti.so.13";

/// Message texts the CLI shows, kept here with the conditions that
/// produce them. The CLI only decides how to render them.
pub mod messages {
    use std::path::Path;

    /// How to get a shim when none was found.
    pub const SHIM_FIX: &str =
        "Build the CUPTI shim with `make gpu-shim` or set CHRONON_CUPTI_SHIM.";
    pub const NO_CUPTI_TITLE: &str = "No libcupti.so.13 found on this host.";
    pub const NO_CUPTI_FIX: &str =
        "Install the CUDA toolkit and set CUDA_HOME, or point CHRONON_CUPTI_LIB at libcupti.so.13.";
    pub const SHIM_FAILED_TITLE: &str = "GPU tracing failed inside the target.";
    pub const SHIM_FAILED_FIX: &str =
        "Set CHRONON_CUPTI_LIB to a libcupti.so.13 matching the CUDA driver, or set CUDA_HOME.";
    pub const NO_CUDA_INIT_TITLE: &str =
        "No GPU activity was captured: the target never initialized CUDA.";
    pub const NO_CUDA_INIT_DETAIL: &str = "The CUDA driver loads the tracing shim at its own initialization, which this process never reached. Programs that only use the GPU through a child process need --subprocesses.";
    pub const NO_ACTIVITY_TITLE: &str =
        "No GPU activity was captured: CUDA initialized but no kernels, memcpys or memsets ran.";

    pub fn no_cupti_detail(shim: Option<&Path>) -> String {
        format!(
            "GPU tracing only works if the target loads its own CUPTI (PyTorch and vLLM wheels do). Shim: {}.",
            shim.map(|p| p.display().to_string()).unwrap_or_default()
        )
    }

    pub fn preflight_line(shim: Option<&Path>, cupti: &Path) -> String {
        format!(
            "GPU tracing: shim {}, CUPTI {}",
            shim.map(|p| p.display().to_string()).unwrap_or_default(),
            cupti.display()
        )
    }
}

/// Trace directories owned by live captures. `fatal_with` exits without
/// running destructors, so it removes these explicitly.
static OWNED_TRACE_DIRS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

pub fn remove_owned_trace_dirs() {
    if let Ok(dirs) = OWNED_TRACE_DIRS.lock() {
        for dir in dirs.iter() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum GpuCaptureError {
    #[error("{0} is already set in the environment; chronon needs it for its own CUPTI shim")]
    InjectionAlreadySet(&'static str),
    #[error("CUPTI shim not found; build it with `make gpu-shim` or point {SHIM_ENV} at libchronon_cupti.so")]
    ShimNotFound,
    #[error("couldn't create the GPU trace directory: {0}")]
    TraceDir(#[source] io::Error),
    #[error("couldn't read the system clock: {0}")]
    Clock(#[source] io::Error),
}

pub struct GpuCollectorHook {
    pub events: Receiver<GpuEvent>,
    pub stats: Arc<GpuAttributionStats>,
}

/// What the sampling side knows about one launch before capturing.
#[derive(Debug, Clone, Copy)]
pub struct LaunchMeta {
    pub correlation: u32,
    pub thread: u64,
    pub launch_us: u64,
}

/// Anything that can take a raw single-thread capture for the deferred
/// pipeline (the session's unwinder; the CLI implements it).
pub trait LaunchCapturer {
    fn capture_thread_deferred(
        &mut self,
        state: &mut chronon_unwind::DeferredCaptureState,
        reuse: chronon_unwind::CapturedSampleBatch,
        thread_id: chronon_process::NativeThreadId,
    ) -> (
        chronon_unwind::CapturedSampleBatch,
        bool,
        chronon_unwind::Result<()>,
    );
}

/// A raw capture of the launching thread, ready for the symbolization
/// worker.
pub struct RawLaunchCapture {
    pub batch: chronon_unwind::CapturedSampleBatch,
    pub capture_us: u64,
    pub via_main_thread: bool,
}

/// Takes the raw capture for one launch: the launching thread, or the
/// main thread when it has no stack (PyTorch's autograd engine runs
/// backward kernels from a C++ worker; the main thread is blocked in the
/// call that started the work). `None` when neither could be captured.
pub fn capture_launch_raw(
    unwinder: &mut dyn LaunchCapturer,
    state: &mut chronon_unwind::DeferredCaptureState,
    meta: LaunchMeta,
    main_thread: u64,
) -> Option<RawLaunchCapture> {
    let mut batch = chronon_unwind::CapturedSampleBatch::default();
    for (tid, via_main_thread) in [(meta.thread, false), (main_thread, true)] {
        if via_main_thread && tid == meta.thread {
            break;
        }
        let Ok(thread) = chronon_process::NativeThreadId::try_from(tid) else {
            continue;
        };
        let (returned, hit, _) = unwinder.capture_thread_deferred(state, batch, thread);
        batch = returned;
        if hit {
            let capture_us = ClockAnchor::now()
                .map(|now| now.epoch_us)
                .unwrap_or(meta.launch_us);
            return Some(RawLaunchCapture {
                batch,
                capture_us,
                via_main_thread,
            });
        }
    }
    None
}

/// Owned by the sampling thread: hands out the shim's launch notices. The
/// ring is created by the shim as `<trace dir>/<pid>.notice` once the
/// target initializes CUDA, so it is opened lazily.
pub struct LaunchHandler {
    path: PathBuf,
    ring: Option<NoticeRing>,
    next_open_attempt: Instant,
    anchor: ClockAnchor,
    pub main_thread: u64,
}

const RING_OPEN_RETRY: std::time::Duration = std::time::Duration::from_millis(20);

impl LaunchHandler {
    fn ring(&mut self) -> Option<&NoticeRing> {
        if self.ring.is_none() {
            let now = Instant::now();
            if now < self.next_open_attempt {
                return None;
            }
            self.next_open_attempt = now + RING_OPEN_RETRY;
            self.ring = NoticeRing::open(&self.path).ok().flatten();
        }
        self.ring.as_ref()
    }

    /// Blocks until the next notice or `deadline`, whichever comes first.
    pub fn wait_until(&mut self, deadline: Instant) -> Option<Notice> {
        match self.ring() {
            Some(ring) => ring.wait_until(deadline),
            None => {
                // No ring yet: sleep in short slices so the file is picked
                // up within one retry interval of appearing.
                let slice = deadline.min(Instant::now() + RING_OPEN_RETRY);
                let sleep_for = slice.saturating_duration_since(Instant::now());
                if !sleep_for.is_zero() {
                    std::thread::sleep(sleep_for);
                }
                None
            }
        }
    }

    pub fn poll(&mut self) -> Option<Notice> {
        self.ring()?.pop()
    }

    pub fn meta(&self, notice: Notice) -> LaunchMeta {
        LaunchMeta {
            correlation: notice.correlation,
            thread: u64::from(notice.thread),
            launch_us: self.anchor.to_epoch_us(notice.launch_ts_ns),
        }
    }

    pub fn now_us(&self) -> u64 {
        ClockAnchor::now().map(|now| now.epoch_us).unwrap_or(0)
    }
}

pub struct GpuCapture {
    /// Set when this capture injects the shim; a child profiler following
    /// a directory its parent owns has none.
    shim: Option<PathBuf>,
    /// CUPTI found on this host during preflight, handed to the shim.
    cupti: Option<PathBuf>,
    trace_dir: PathBuf,
    owns_trace_dir: bool,
    anchor: ClockAnchor,
    target_pid: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    hook: Mutex<Option<GpuCollectorHook>>,
    launch_handler_taken: Mutex<bool>,
    tail: Mutex<Option<JoinHandle<io::Result<()>>>>,
    tail_stats: Arc<TailStats>,
    attribution_stats: Arc<GpuAttributionStats>,
}

/// What a finished session found, for the CLI to render.
pub enum GpuAssessment {
    /// The shim could not set CUPTI up in the target; the message says why.
    ShimFailed(String),
    /// The shim never wrote its header: the target never initialized CUDA.
    NoCudaInit,
    /// CUDA initialized but no kernel, memcpy or memset ran.
    NoActivity,
    Captured,
}

pub struct GpuSummary {
    /// The shim wrote its header, so the target initialized CUDA.
    pub shim_loaded: bool,
    /// Last status from the shim: `(is_error, message)`.
    pub shim_status: Option<(bool, String)>,
    pub activities: u64,
    pub busy_ns: u64,
    pub attributed: u64,
    pub latency_median_us: u32,
    pub latency_max_us: u32,
    pub tail_error: Option<io::Error>,
}

impl GpuSummary {
    #[must_use]
    pub fn assessment(&self) -> GpuAssessment {
        if let Some((true, message)) = &self.shim_status {
            return GpuAssessment::ShimFailed(message.clone());
        }
        if self.activities > 0 {
            GpuAssessment::Captured
        } else if self.shim_loaded {
            GpuAssessment::NoActivity
        } else {
            GpuAssessment::NoCudaInit
        }
    }
}

/// Where the shim and CUPTI will come from, known before the target starts.
pub struct Preflight<'a> {
    pub shim: Option<&'a Path>,
    pub cupti: Option<&'a Path>,
}

impl GpuCapture {
    /// Locates the shim, creates the trace directory and starts following
    /// it. The spawned child is named later through [`Self::attach`].
    pub fn start() -> Result<Self, GpuCaptureError> {
        if std::env::var_os(INJECTION_ENV).is_some() {
            return Err(GpuCaptureError::InjectionAlreadySet(INJECTION_ENV));
        }
        let shim = locate_shim().ok_or(GpuCaptureError::ShimNotFound)?;
        let cupti = locate_cupti();
        let trace_dir = std::env::temp_dir().join(format!(
            "chronon-gpu-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir(&trace_dir).map_err(GpuCaptureError::TraceDir)?;
        if let Ok(mut dirs) = OWNED_TRACE_DIRS.lock() {
            dirs.push(trace_dir.clone());
        }
        Self::new(Some(shim), cupti, trace_dir, true, 0)
    }

    /// Follows `<trace_dir>/<pid>.bin` for a process whose parent was
    /// spawned with `--gpu`. Used by internal subprocess profilers: the
    /// target inherited the injection environment, so its own trace file
    /// appears in the parent's directory.
    pub fn follow(trace_dir: PathBuf, pid: i32) -> Result<Self, GpuCaptureError> {
        Self::new(
            None,
            None,
            trace_dir,
            false,
            u32::try_from(pid).unwrap_or(0),
        )
    }

    fn new(
        shim: Option<PathBuf>,
        cupti: Option<PathBuf>,
        trace_dir: PathBuf,
        owns_trace_dir: bool,
        pid: u32,
    ) -> Result<Self, GpuCaptureError> {
        let anchor = ClockAnchor::now().map_err(GpuCaptureError::Clock)?;
        let (sender, events) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let target_pid = Arc::new(AtomicU32::new(pid));
        let tail_stats = Arc::new(TailStats::default());
        let attribution_stats = Arc::new(GpuAttributionStats::default());
        let tail = {
            let dir = trace_dir.clone();
            let stop = Arc::clone(&stop);
            let target_pid = Arc::clone(&target_pid);
            let stats = Arc::clone(&tail_stats);
            std::thread::Builder::new()
                .name("chronon-gpu-tail".into())
                .spawn(move || {
                    // The file is named after the child, which is unknown
                    // until the spawn returns.
                    let pid = loop {
                        match target_pid.load(Ordering::Acquire) {
                            0 if stop.load(Ordering::Acquire) => return Ok(()),
                            0 => std::thread::sleep(std::time::Duration::from_millis(5)),
                            pid => break pid,
                        }
                    };
                    let path = dir.join(format!("{pid}.bin"));
                    crate::tail::follow(&path, anchor, &stop, stats, |event| {
                        // A closed receiver means the collector is gone;
                        // keep draining the file so the stats stay honest.
                        let _ = sender.send(event);
                    })
                })
                .map_err(GpuCaptureError::TraceDir)?
        };
        Ok(Self {
            shim,
            cupti,
            trace_dir,
            owns_trace_dir,
            anchor,
            target_pid,
            stop,
            hook: Mutex::new(Some(GpuCollectorHook {
                events,
                stats: Arc::clone(&attribution_stats),
            })),
            launch_handler_taken: Mutex::new(false),
            tail: Mutex::new(Some(tail)),
            tail_stats,
            attribution_stats,
        })
    }

    /// Variables the spawned target needs so the driver loads the shim and
    /// the shim finds this capture's directory. Empty for a follower.
    pub fn environment(&self) -> Vec<(&'static str, &std::ffi::OsStr)> {
        let Some(shim) = &self.shim else {
            return Vec::new();
        };
        let mut vars = vec![
            (INJECTION_ENV, shim.as_os_str()),
            (TRACE_PATH_ENV, self.trace_dir.as_os_str()),
        ];
        if let Some(cupti) = &self.cupti {
            vars.push((CUPTI_LIB_ENV, cupti.as_os_str()));
        }
        vars
    }

    #[must_use]
    pub fn preflight(&self) -> Preflight<'_> {
        Preflight {
            shim: self.shim.as_deref(),
            cupti: self.cupti.as_deref(),
        }
    }

    pub fn trace_dir(&self) -> &Path {
        &self.trace_dir
    }

    /// Names the spawned child so the tail knows which trace file to follow.
    pub fn attach(&self, pid: i32) {
        self.target_pid
            .store(u32::try_from(pid).unwrap_or(0), Ordering::Release);
    }

    /// Hands the event channel to whoever builds the collector. Only the
    /// first caller gets it.
    pub fn take_hook(&self) -> Option<GpuCollectorHook> {
        self.hook.lock().ok()?.take()
    }

    /// The launch handler for the sampling thread, following
    /// `<trace dir>/<pid>.notice`. Only the first caller gets it; `pid` is
    /// also the target's main thread for the fallback capture.
    pub fn take_launch_handler(&self, pid: i32) -> Option<LaunchHandler> {
        let mut taken = self.launch_handler_taken.lock().ok()?;
        if *taken {
            return None;
        }
        *taken = true;
        Some(LaunchHandler {
            path: self.trace_dir.join(format!("{pid}.notice")),
            ring: None,
            next_open_attempt: Instant::now(),
            anchor: self.anchor,
            main_thread: u64::from(pid.cast_unsigned()),
        })
    }

    /// Tells the tail to finish. The collector's `finish` then drains the
    /// channel until the tail thread closes it.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    pub fn summary(&self) -> GpuSummary {
        self.stop();
        let tail_error = self
            .tail
            .lock()
            .ok()
            .and_then(|mut tail| tail.take())
            .and_then(|handle| match handle.join() {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(error),
                Err(_) => Some(io::Error::other("GPU tail thread panicked")),
            });
        let (latency_median_us, latency_max_us) = self
            .attribution_stats
            .latencies_us
            .lock()
            .map(|latencies| {
                let mut sorted = latencies.clone();
                sorted.sort_unstable();
                (
                    sorted.get(sorted.len() / 2).copied().unwrap_or(0),
                    sorted.last().copied().unwrap_or(0),
                )
            })
            .unwrap_or((0, 0));
        GpuSummary {
            shim_loaded: self.tail_stats.shim_loaded.load(Ordering::Acquire),
            shim_status: self.tail_stats.status.lock().ok().and_then(|s| s.clone()),
            activities: self.tail_stats.activities.load(Ordering::Relaxed),
            busy_ns: self.tail_stats.busy_ns.load(Ordering::Relaxed),
            attributed: self.attribution_stats.attributed.load(Ordering::Relaxed),
            latency_median_us,
            latency_max_us,
            tail_error,
        }
    }
}

impl Drop for GpuCapture {
    fn drop(&mut self) {
        self.stop();
        if let Some(tail) = self.tail.lock().ok().and_then(|mut tail| tail.take()) {
            let _ = tail.join();
        }
        if self.owns_trace_dir {
            let _ = std::fs::remove_dir_all(&self.trace_dir);
            if let Ok(mut dirs) = OWNED_TRACE_DIRS.lock() {
                dirs.retain(|dir| *dir != self.trace_dir);
            }
        }
    }
}

/// Mirrors the shim's own search so the preflight can say where CUPTI will
/// come from, or that this host has none: `CHRONON_CUPTI_LIB`, then the
/// toolkit roots, then the loader's own paths.
fn locate_cupti() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(CUPTI_LIB_ENV) {
        let path = PathBuf::from(path);
        return path.is_file().then_some(path);
    }
    let roots: Vec<PathBuf> = ["CUDA_HOME", "CUDA_PATH"]
        .iter()
        .filter_map(|var| std::env::var_os(var).map(PathBuf::from))
        .chain([PathBuf::from("/usr/local/cuda"), PathBuf::from("/opt/cuda")])
        .collect();
    let subs = [
        "lib64",
        "targets/x86_64-linux/lib",
        "extras/CUPTI/lib64",
        "targets/sbsa-linux/lib",
    ];
    for root in &roots {
        for sub in subs {
            let candidate = root.join(sub).join(CUPTI_SONAME);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let ld_paths = std::env::var_os("LD_LIBRARY_PATH")
        .map(|value| std::env::split_paths(&value).collect::<Vec<_>>())
        .unwrap_or_default();
    for dir in ld_paths
        .iter()
        .chain([PathBuf::from("/usr/lib"), PathBuf::from("/usr/lib64")].iter())
    {
        let candidate = dir.join(CUPTI_SONAME);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn locate_shim() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(SHIM_ENV) {
        let path = PathBuf::from(path);
        return path.is_file().then_some(path);
    }
    let exe = std::env::current_exe().ok()?;
    let exe_dir = exe.parent()?;
    let candidates = [
        exe_dir.join(SHIM_FILE_NAME),
        exe_dir.join("../lib/chronon").join(SHIM_FILE_NAME),
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("shim")
            .join(SHIM_FILE_NAME),
    ];
    candidates.into_iter().find(|path| path.is_file())
}
