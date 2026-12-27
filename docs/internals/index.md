---
title: "How Chronon Works"
description: "Follow one profile from attach to output file, and see how Chronon reads Python stacks from outside the process."
---

<div class="chr-dawn chr-dawn--dusk" markdown>

# How Chronon Works

</div>

Chronon is a **sampling profiler** for Python. It runs as a separate process
and reads the call stacks of a running CPython process out of its memory,
without injecting code or importing modules there. It supports upstream
CPython 3.13 through 3.15 plus Chronon's patched CPython 3.12 runtime, on Linux
(x86-64 and AArch64) and macOS (AArch64; Intel Macs only as an untested source
build).

This page follows one profile from attach to output file and links to the page
that explains each step in full. It is for contributors, and for users who want
to know what a profile can and cannot tell them. For command usage, start with
the [User Guide](../guide/index.md).

---

## The big picture

The program being profiled is called the **target**.
A profile has three phases:

1. Attach to the target and find the Python runtime in its memory.
2. Sample the call stacks of its threads at the chosen rate.
3. Finish the output file in the selected format.

### What Chronon writes to the target

Chronon reads the target's memory, with one exception. On Python 3.15 and the
patched 3.12 runtime, Chronon stores the address of the frame it last saw (a
**frame** is CPython's record of one active function call) in
`last_profiled_frame`, a pointer-sized field that CPython reserves for profilers
in each thread state. Together with a sequence counter that CPython maintains,
this bookmark tells Chronon which frames have not returned since the previous
sample, so it can skip reading them again.

Chronon writes the field only when it does not already hold the thread's
current top frame. It never writes it with `--no-cache` or `--native-only`, on
Python 3.13 and 3.14, or for core files. The program's own objects, code, and variables
are never modified. See
[The frame cache](profiling-fast.md#the-frame-cache).

---

## Phase 1: Attaching to the target

Before sampling can begin, Chronon must locate the Python runtime inside
the target process and understand its memory layout.

### Finding PyRuntime

CPython stores all of its global state in a struct called `_PyRuntime`.
The profiler needs to find its address in the target's memory. It goes through
the binaries that the target has loaded (ELF files on Linux, Mach-O files on
macOS) and looks for a section named `PyRuntime`. That section is in the `python`
executable or, if Python was built with a shared library, in `libpython`.

### Reading debug offsets

At the `PyRuntime` address, CPython 3.13 and later stores a **debug offsets**
struct. (The patched 3.12 runtime stores it a little further into the same
struct.) This is a contract between CPython and external profilers: a
table of byte offsets that tells the profiler where to find every
field it needs inside CPython's internal structures, whose layout changes from
version to version:

- Where `InterpreterState` lives relative to `PyRuntime`
- Where `ThreadState` fields are (current frame, thread ID, status flags)
- Where frame fields are (code object pointer, previous frame pointer)
- Where code object fields are (function name, filename, linetable)

The struct starts with a magic cookie for validation and a version number.
The table itself also differs between CPython 3.12, 3.13, 3.14, and 3.15, so
Chronon reads the version first and then parses the rest accordingly.

### Locating the interpreter

Using the `interpreters_head` offset, Chronon reads a pointer from
`PyRuntime` to the first `InterpreterState`. This is the root of all
thread and frame data. Every Python thread and its call stack is
reachable from here.

---

## Phase 2: Sampling

The sampling loop runs at the configured per-thread rate until the duration
expires, the target exits, or the user presses Ctrl+C.

Each iteration is one **sampling pass** over the target's threads:

1. **Check termination.** Has the duration expired? Did the user press Ctrl+C?
   Is the target still alive?

2. **Rate limit.** Wait for the next sampling deadline. Deadlines are `1/rate`
   seconds apart (10 ms at the default `--rate 100`), and the time spent
   on a pass counts toward the interval. A pass captures every
   eligible thread, so the interval is not divided by thread count. Rate 0
   means sample as fast as possible with no wait.

3. **Read the stacks.** Read the call stack of each thread, as the next section
   explains. One stack is one **sample**.

4. **Record.** Pass the collected stacks to the collector for the selected
   output format (see [Phase 3](#phase-3-finalize)).

### Reading a sample

To collect one sample, the profiler follows CPython's pointers from the runtime
down to the frame that is running, and from there from caller to caller. Every step
is a read across the boundary between the two processes:

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 340 272" role="img" aria-labelledby="one-sample-title one-sample-desc">
  <title id="one-sample-title">One sample, pointer by pointer</title>
  <desc id="one-sample-desc">The _PyRuntime struct points to the interpreter, which points to a thread, which points to the newest frame, which points to its caller. Each frame also points to its own code object, which holds the name of the function: parse for the newest frame, main for its caller.</desc>
  <rect class="fig-box" x="8" y="4" width="140" height="40" rx="5"/>
  <text class="t-mono" x="78" y="28.5">_PyRuntime</text>
  <path class="fig-line" d="M78 44 V59" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="8" y="60" width="140" height="40" rx="5"/>
  <text x="78" y="84.5">interpreter</text>
  <path class="fig-line" d="M78 100 V115" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="8" y="116" width="140" height="40" rx="5"/>
  <text x="78" y="140.5">thread</text>
  <path class="fig-line" d="M78 156 V171" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="8" y="172" width="140" height="40" rx="5"/>
  <text x="78" y="196.5">newest frame</text>
  <path class="fig-line" d="M78 212 V227" marker-end="url(#arrow)"/>
  <path class="fig-line" d="M148 192 H191" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="192" y="172" width="140" height="40" rx="5"/>
  <g class="fig-in-3">
    <rect class="fig-box fig-box--accent" x="192" y="172" width="140" height="40" rx="5"/>
  </g>
  <text class="t-sm" x="262" y="188">code object</text>
  <text class="t-mono" x="262" y="203">parse()</text>
  <rect class="fig-box" x="8" y="228" width="140" height="40" rx="5"/>
  <text x="78" y="252.5">its caller</text>
  <path class="fig-line" d="M148 248 H191" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="192" y="228" width="140" height="40" rx="5"/>
  <g class="fig-in-4">
    <rect class="fig-box fig-box--accent" x="192" y="228" width="140" height="40" rx="5"/>
  </g>
  <text class="t-sm" x="262" y="244">code object</text>
  <text class="t-mono" x="262" y="259">main()</text>
  <rect class="fig-ring fig-blink" x="8" y="4" width="140" height="40" rx="5" style="--at:0"/>
  <rect class="fig-ring fig-blink" x="8" y="60" width="140" height="40" rx="5" style="--at:1.2"/>
  <rect class="fig-ring fig-blink" x="8" y="116" width="140" height="40" rx="5" style="--at:2.4"/>
  <rect class="fig-ring fig-blink" x="8" y="172" width="140" height="40" rx="5" style="--at:3.6"/>
  <rect class="fig-ring fig-blink" x="8" y="228" width="140" height="40" rx="5" style="--at:5.6"/>
</svg>
<figcaption>Chronon follows the pointers from top to bottom. Each frame leads to a code object, which holds the function's name.</figcaption>
</figure>

Interpreters and threads are also linked lists: their `next` pointers lead to
the others. Along with each stack, Chronon records whether the thread holds the GIL
(global interpreter lock, which lets only one thread run Python code at a time) and
whether it is collecting garbage (GC). Some [modes](#profiling-modes) also need to
know whether the thread is on a CPU, which the operating system reports, or whether
it has a live exception.

Each read copies memory out of the target's address space. On Linux this uses
`process_vm_readv(2)`, a syscall that copies memory from another process without
stopping it. On macOS it uses `mach_vm_read_overwrite()`.

Every frame points to the code object of its function, which holds the name, the file,
and the line table. To find the line number, Chronon combines two values. The frame's `instr_ptr`
points at the bytecode instruction that is running, and the code object's
`co_linetable` is a compressed table that maps bytecode ranges to source
locations (line, end line, column, end column).

### Why this stays fast

Every read of another process's memory is a kernel call, so Chronon's speed
depends on making few of them. It has three ways to do that:

- **It reads more per call.** CPython keeps frames in contiguous chunks of
  memory, so Chronon copies a whole chunk and walks the frames in its local
  copy. On Linux, one `process_vm_readv(2)` call can also fetch the interpreter
  state, the thread state, and the frame that Chronon expects to be on top. Of
  each state it reads only the start, up to the last field it needs.
- **It remembers what has not changed.** Function names, file names, and line
  tables are cached, and counters inside CPython tell Chronon when a cached
  entry is out of date. Native symbols stay cached until the target loads or
  unloads a library.
- **It skips the unchanged part of a stack.** On Python 3.15 and the patched
  3.12 runtime, the `last_profiled_frame` bookmark shows which frames
  have not returned since the previous sample, and Chronon reuses them.

If a cached value is stale or a prediction is wrong, Chronon reads the data
again. When everything matches, even a deep stack costs little more than one
batched read. Memory use grows with the number of different stacks and frames,
because most formats store repeated stacks once.
[Profiling Fast](profiling-fast.md) explains each mechanism and what it saves.

### Torn stacks

Reading a thread's frame chain requires multiple memory reads: follow the
`current_frame` pointer, read it, follow `previous`, read it, and so on.
Between any two reads, the target thread continues executing and may push
or pop frames. This can produce a **torn stack**: an inconsistent snapshot
where some frames belong to the old call stack and some to the new one.

By default, Chronon reads without stopping the target. When it detects a torn
stack, it tries again, up to 8 times in total, and then records nothing for that
thread in this pass. How often this happens depends on how fast the target
calls and returns; `--show-stats` reports the count. On Python 3.13 and 3.14,
some torn stacks look complete and are recorded without their outer callers,
mostly in code that uses generators. On Python 3.15, the time of a generator can go to
the function that consumes it.

`--blocking` stops each thread while its stack is read, which eliminates torn
stacks and costs the target a short pause per sample.
[Blocking vs Non-blocking](blocking-mode.md) compares the two on a real program.

---

## Phase 3: Finalize

What is left to do when sampling ends depends on the output format, because
each one handles samples differently during Phase 2:

| Formats | During sampling | At the end |
|---------|-----------------|------------|
| Binary, Perfetto trace (`chrometrace`) | Stream records to a temporary file beside the output | Complete the file and move it into place |
| Gecko, Speedscope | Write per-thread records to temporary files | Read them back and write the JSON |
| Flamegraph, Stackcollapse, pprof | Count identical stacks in memory | Write the aggregated profile |
| Pyroscope | Aggregate stacks in memory and upload one window at a time | Upload the last window |

The local formats replace the output file only when the new one is complete, so an
interrupted write cannot leave a truncated profile under that name.
[Output formats](../guide/concepts.md#output-formats) helps you choose one.

---

## Profiling modes

The profiling mode decides **which threads** Chronon records in each pass. The
default, `wall`, takes every thread, whatever it is doing. `cpu`, `gil`, and
`exception` keep only the threads that are in that state, and skip the others
before reading their stacks. `all` takes every thread, as `wall` does, and also asks
the operating system which ones are on a CPU.

[Profiling mode filtering](sampling-python.md#profiling-mode-filtering) lists the
modes and the state that each one tests.
[Profiling modes and thread state](../guide/concepts.md#profiling-modes-and-thread-state)
in the guide helps you choose one.

---

## Detailed subsystem pages

Each of these pages explains one part in full:

<div class="chr-cards" markdown>

- **[Process Lifecycle](process-lifecycle.md)**

    Startup polling, Python runtime discovery, and detection of process exit and `exec`.

- **[Sampling Python](sampling-python.md)**

    The sampling loop, thread discovery, frame walking, line number resolution, and error handling.

- **[Profiling Fast](profiling-fast.md)**

    Stack chunk bulk reads, frame caching, code object caching, zero-copy frames.

- **[Blocking vs Non-blocking](blocking-mode.md)**

    Which torn stacks Chronon can detect, how it stops threads, and how `--blocking` relates
    to `--native`.

- **[Native Stack Unwinding](native-unwinding.md)**

    Stopping the target, reading registers and stack memory, DWARF and frame pointer unwinding.

- **[Modules and Symbols](modules-and-symbols.md)**

    Which library an instruction address belongs to, and which function and source line it
    stands for.

- **[Hybrid Merging](hybrid-merging.md)**

    Putting the Python frames in their places between the native ones.

- **[Sampling with `--perf`](perf-mode.md)**

    The `perf_event_open` capture engine: performance counters, ring buffers, offline
    unwinding, and Python perf maps.

- **[Core Dump Analysis](core-dumps.md)**

    Post-mortem debugging of crashed Python processes from core files.

- **[Local Variable Inspection](locals.md)**

    Reading `localsplus` from frames, bounded object graph rendering, type-specific value
    extraction.

- **[Subprocess Tracking](subprocess-tracking.md)**

    How `--subprocesses` finds child processes and starts a child profiler for each.

- **[Binary Profile Format](binary-format.md)**

    The compact binary output format: deduplication, varint encoding, delta compression.

</div>
