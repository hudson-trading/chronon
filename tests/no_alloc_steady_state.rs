//! Steady-state frame-cache allocation budget.
//!
//! Samples a live Python process in-process through the library API with the
//! frame cache enabled, warms it until hits dominate, then measures how many
//! heap blocks each additional sample allocates through a counting global
//! allocator (every `alloc`/`realloc` is one block).
//!
//! The public `get_stack_trace` facade materializes
//! `Vec<InterpreterResult>` and `Vec<ThreadInfo>` per sample. Each frame walk
//! also allocates the frame vector that moves into the returned `FrameList`.
//! The assertion leaves a small envelope above the measured eight-block
//! baseline so occasional misses and scheduling noise do not make it flaky.
//!
//! Run with:
//!   CHRONON_TEST_PYTHON=$(uv python find 3.15.0rc1) \
//!     cargo test --test no_alloc_steady_state -- --ignored --nocapture
//!
//! The test is `#[ignore]`d by default because it needs a Python >= 3.15
//! interpreter with frame-cache (last_profiled_frame) support and exclusive
//! use of the process-global counting allocator.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use chronon::{FrameCacheConfig, PythonUnwindConfig, PythonUnwinder, UnwinderConfig};

mod common;
use common::{retry_with_backoff, spawn_ready_python_fixture};

/// Counts allocated blocks and requested bytes.
struct CountingAlloc;

static BLOCKS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        BLOCKS.fetch_add(1, Relaxed);
        BYTES.fetch_add(layout.size() as u64, Relaxed);
        // SAFETY: forwarded unchanged to the system allocator.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: forwarded unchanged to the system allocator.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        BLOCKS.fetch_add(1, Relaxed);
        BYTES.fetch_add(new_size as u64, Relaxed);
        // SAFETY: forwarded unchanged to the system allocator.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[derive(Clone, Copy)]
struct HeapStats {
    blocks: u64,
    bytes: u64,
}

fn heap_stats() -> HeapStats {
    HeapStats {
        blocks: BLOCKS.load(Relaxed),
        bytes: BYTES.load(Relaxed),
    }
}

/// Warmup samples before the measurement window.
const WARMUP_SAMPLES: usize = 200;

/// Samples inside the measurement window.
const MEASURED_SAMPLES: usize = 500;

/// Maximum allocated heap blocks per sample at steady state.
///
/// One block above the measured baseline accommodates scheduling variation.
const MAX_BLOCKS_PER_SAMPLE: f64 = 9.0;

/// Steady-stack workload: every thread parks in a single leaf frame forever,
/// so the frame cache serves full hits once warmed. The socket connect doubles
/// as the readiness signal.
const BUSY_SCRIPT: &str = r#"
import socket, threading, time

sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
sock.connect(('localhost', {port}))

def spin_leaf():
    x = 0
    while True:
        x = x + 1

def d3():
    spin_leaf()

def d2():
    d3()

def d1():
    d2()

def worker():
    d1()

def sleeper():
    time.sleep(100000)

for _ in range(3):
    threading.Thread(target=worker, daemon=True).start()
threading.Thread(target=sleeper, daemon=True).start()
sock.sendall(b'ready')
d1()
"#;

fn attach_with_retry(pid: i32) -> chronon::InitializedPythonUnwinder {
    retry_with_backoff(20, || {
        let config = UnwinderConfig {
            python: PythonUnwindConfig {
                frame_cache: Some(FrameCacheConfig::default()),
                ..Default::default()
            },
            ..Default::default()
        };
        let unwinder = PythonUnwinder::with_config(pid, config)?;
        assert!(
            unwinder.supports_frame_cache(),
            "target Python lacks frame cache support (need >= 3.15); \
             point CHRONON_TEST_PYTHON at a 3.15+ interpreter"
        );
        unwinder.init(chronon::ThreadSelection::AllThreads)
    })
    .expect("attach/init never succeeded")
}

#[test]
#[ignore = "needs CHRONON_TEST_PYTHON >= 3.15 and the process-global counting allocator"]
fn steady_state_samples_stay_within_allocation_budget() {
    let (fixture, _stream) = spawn_ready_python_fixture(BUSY_SCRIPT, b"ready")
        .expect("python fixture never became ready");
    let mut unwinder = attach_with_retry(fixture.pid());

    // Warm up: first-sight interning, cache slot creation, and facade growth
    // all happen here. Keep sampling until the workload's spin leaf is visible
    // so the measurement window starts on real stacks.
    let mut saw_leaf = false;
    for _ in 0..WARMUP_SAMPLES {
        if let Ok(trace) = unwinder.get_stack_trace() {
            saw_leaf |= trace
                .iter()
                .flat_map(|interp| &interp.threads)
                .flat_map(|thread| &thread.stack)
                .any(|frame| frame.is_func("spin_leaf"));
        }
        std::thread::sleep(Duration::from_micros(500));
    }
    assert!(saw_leaf, "workload leaf never appeared during warmup");

    let (hits_before, misses_before) = unwinder
        .frame_cache_stats()
        .map(|stats| (stats.hits, stats.misses))
        .expect("frame cache must be enabled");

    // Measurement window.
    let heap_before = heap_stats();
    let mut sampled = 0u64;
    for _ in 0..MEASURED_SAMPLES {
        if unwinder.get_stack_trace().is_ok() {
            sampled += 1;
        }
    }
    let heap_after = heap_stats();

    let (hits_after, misses_after) = unwinder
        .frame_cache_stats()
        .map(|stats| (stats.hits, stats.misses))
        .expect("frame cache must be enabled");

    assert!(
        sampled >= (MEASURED_SAMPLES as u64) * 9 / 10,
        "too many failed samples ({sampled}/{MEASURED_SAMPLES}); target died?"
    );

    // The measurement is only meaningful when the cache actually served the
    // window: demand mostly hits, not walks.
    let hits = hits_after - hits_before;
    let misses = misses_after - misses_before;
    assert!(
        hits > misses * 4,
        "window was not full-hit-heavy (hits={hits}, misses={misses}); \
         the budget below only holds at steady state"
    );

    let blocks = heap_after.blocks - heap_before.blocks;
    let per_sample = blocks as f64 / sampled as f64;
    eprintln!(
        "steady state: {blocks} blocks / {sampled} samples = {per_sample:.2} blocks/sample \
         ({} bytes total, hits={hits}, misses={misses})",
        heap_after.bytes - heap_before.bytes,
    );

    assert!(
        per_sample <= MAX_BLOCKS_PER_SAMPLE,
        "steady-state allocation budget exceeded: {per_sample:.2} blocks/sample \
         (budget {MAX_BLOCKS_PER_SAMPLE}). Move the new allocation into reused \
         storage or raise the budget with measurements."
    );
}
