# GPU Tracing

`--gpu` adds CUDA device activity to a profile without giving up the
out-of-process design. Chronon still never runs its own code inside the
target. Instead it asks the CUDA driver to load a small shim, and the shim
uses NVIDIA's CUPTI Activity API to stream what the GPU did to a file that
chronon follows, and tells chronon the moment a thread launches work so
chronon can read that thread's stack right then.

## The injection hook

When `CUDA_INJECTION64_PATH` names a shared library, `libcuda` loads it
during driver initialization (the first `cuInit`, which the runtime makes
on the first CUDA call) and calls its exported `InitializeInjection`.
Nsight Systems and Parca use the same hook. It needs no change to the
target, no `LD_PRELOAD`, and no privileges, but it only fires for
processes that start with the variable set. That is why `--gpu` is spawn
only: a process attached with `--pid` already initialized its driver.

Chronon sets two variables on the child: `CUDA_INJECTION64_PATH`
pointing at `libchronon_cupti.so`, and `CHRONON_GPU_TRACE` naming a
temporary directory. Each process that initializes CUDA writes
`<pid>.bin` and `<pid>.notice` there, so forked workers get their own
files. `CHRONON_CUPTI_LIB`, when chronon found a `libcupti.so.13` on the
host, tells the shim where to load it from if the process has none.

## The shim

`chronon-gpu/shim/chronon_cupti.c` is plain C. It links against nothing
but libc and resolves CUPTI at runtime, from whichever `libcupti.so.13`
the process can reach: one already loaded (PyTorch wheels ship their
own), `CHRONON_CUPTI_LIB`, the directory of the loaded `libcudart`, the
CUDA toolkit under `CUDA_HOME`, or the loader's own paths. It writes a
status record saying which one it took, or why none worked, so the
profiler can tell "no CUDA in this target" from "CUPTI missing". In
`InitializeInjection` it:

- registers a timestamp callback returning `CLOCK_MONOTONIC` nanoseconds,
  so every record is already on the clock chronon samples with;
- switches CUPTI's thread ids to OS tids with `cuptiSetThreadIdType`;
- enables the `CONCURRENT_KERNEL`, `MEMCPY` and `MEMSET` activity kinds,
  and API records only for the runtime and driver entry points that
  enqueue device work (`cudaLaunch*`, `cuLaunch*`, graph launches,
  memcpy and memset), selected by name through `cuptiGetCallbackName`
  so new entry points in later CUDA releases are picked up;
- subscribes to the launch callbacks and, at API entry, posts a launch
  notice (see below);
- sets a 100 ms flush period so records reach the file while the target
  is running, and flushes everything in an `atexit` handler.

Records are fixed-size (56 bytes) in a binary format that the
`chronon-gpu` crate decodes. Kernel names are interned once per process
through string records. A kernel record carries device, context and
stream ids, its `[start, end)` on the device, and a correlation id. A
launch API record carries the same correlation id plus the host thread
and the `[start, end)` of the launch call. The file header is flushed as
soon as it is written, so the profiler sees the file exist before the
first activity buffer completes.

## Launch notices

CUPTI delivers kernel records only after the kernel finishes, long after
the launching thread has moved on, so the stack has to be taken at launch
time. The shim maps a small shared-memory ring, `<pid>.notice`, and on
every launch callback appends `{tid, correlation id, timestamp}` and
wakes a futex. Notices are rate limited to one per 100 µs per thread;
launches in between reuse the thread's previous capture (see
Attribution).

Chronon's sampling thread sleeps on that futex instead of a timer between
ticks. A notice wakes it within tens of microseconds; it then reads only
the launching thread:

- Python-only sessions walk that thread's frames directly, keyed by the
  thread state address remembered from earlier sweeps (or found by walking
  the interpreter's thread list for a thread never seen before).
- Sessions with native unwinding stop that one thread for a bounded time
  (2 ms), copy its stack, resume it, and queue the raw capture to the
  symbolization worker like a normal sample. Every stop the capture
  requested is released before it returns, on success and on error.
- A launching thread with no Python frames (PyTorch's autograd engine
  runs backward kernels from a C++ worker) falls back to the main thread,
  which is blocked in the call that started the work; the stack gets a
  `<launched from thread N, stack of main thread>` marker frame.

The capture bypasses the sampling-mode filter: a launch is always
interesting, whatever the thread's GIL or CPU state at that moment.

The native-only sweep takes a couple of milliseconds across all threads,
longer than a launch burst, so it offers the launch handler an idle point
between threads where nothing is stopped; notices arriving mid-sweep are
captured there instead of after it.

## Following the trace

A tail thread polls `<pid>.bin`, decodes complete records and keeps a
partial trailing record for the next read, and pairs every activity with
the launch API record that enqueued it. The two can arrive in either
order, so unmatched activities wait up to two seconds for their launch
before being emitted unattributed. A launch stays in the map after it
matches because one `cudaGraphLaunch` yields a kernel record per graph
node, all with its correlation id. Timestamps are converted from
monotonic nanoseconds to the profile's epoch microseconds through an
anchor taken when the capture starts.

## Attribution

Events reach the collector through `GpuAttributor`, a wrapper around the
real collector. Captures arrive keyed by correlation id; a kernel event
with a capture of its own takes it, a rate-limited launch takes the newest
capture on the same thread at or before its launch time, and anything
else lands under a `<GPU n>` root. Events are held until the sample
timeline has passed their launch, because captures travel behind earlier
sweeps through the symbolization queue while events come straight from
the tail.

The matched stack plus a `[GPU] <kernel>` leaf then goes to the real
collector through `Collector::collect_gpu`, together with the number of
sampling intervals to charge. A kernel's duration is split into whole
intervals plus a remainder that rounds up with probability equal to its
fraction of an interval (a hash of the correlation id, so profiles are
reproducible). Every kernel's expected weight equals its duration and
totals match GPU busy time. The default implementation renders the event
as that many samples on a pseudo thread per device, context and stream
(CUPTI stream ids are only unique within a context). Chrometrace overrides
it and writes a named child track of the process per stream, with one
slice per kernel.

## Subprocesses

A child that initializes CUDA (vLLM's engine core, a `DataLoader`
worker) inherits the injection environment and writes its own files to
the same directory. With `--subprocesses`, the parent hands that
directory to each internal subprocess profiler through
`CHRONON_GPU_TRACE_DIR`, and the child profiler follows its own target's
trace and notice files. The parent owns the directory and removes it on
every exit path.

## Limits

- Attribution is as fine as the notice rate: launches within 100 µs of
  the previous one on the same thread share its capture. A launch burst
  shorter than chronon's reaction (tens of microseconds for Python
  targets, a few hundred for native stacks) is charged to wherever the
  thread was by the time the capture ran.
- Kernels replayed from a CUDA graph all carry the correlation id of the
  `cudaGraphLaunch` call, so every node is charged to the stack that
  launched the graph, not to the code that captured it.
- One CUPTI subscriber per process: a target that also runs
  `torch.profiler` with CUPTI will conflict with the shim.
- A target that `exec`s a new image is not followed; chronon stops with
  its usual "changed process image" error.
- A target killed by `SIGKILL` loses at most the last 100 ms of records
  (the flush period); `SIGINT` and normal exit lose nothing.
