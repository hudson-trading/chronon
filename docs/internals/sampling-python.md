---
description: "How one sampling pass finds the threads, walks their Python frames, and resolves function names and line numbers."
---

# Sampling Python

Once Chronon has [attached to the target](process-lifecycle.md#finding-pyruntime) and
located CPython's runtime structures, it starts sampling: at regular intervals it
reads the call stack of every thread it is interested in and records what it finds.
One such round is a **sampling pass**, and one thread's stack at one moment is a
**sample**.

This page follows one sampling pass from start to end: finding the threads, reading their
state, walking their frames, and turning each frame into a function name and a
line number. It describes what Chronon reads and why.
[Profiling Fast](profiling-fast.md) then explains how it does so with few system
calls.

---

## The sampling loop

The [overview](index.md) introduced the three phases of a run: attach, sample,
finalize. Nearly all of the time goes into the second phase, which is a loop.

Each pass takes one sample of every thread and hands the records to the output
collector. The profiler then checks whether it should stop because the duration
expired, the target exited, or the user pressed Ctrl+C, and sleeps until the next pass
is due. `--rate` sets how often each thread is sampled: `--rate 1k` means 1,000 times
per second, so a pass is due every millisecond. These deadlines are fixed in advance,
and the time that a pass takes only shortens the sleep that follows it:

<figure class="chr-fig">
<svg viewBox="0 0 420 116" role="img" aria-labelledby="deadlines-title deadlines-desc">
  <title id="deadlines-title">The deadlines of the sampling loop</title>
  <desc id="deadlines-desc">A time line with a deadline every millisecond. Four passes each start on a deadline, with a sleep between one pass and the next. The second pass takes longer. Its sleep is shorter, and the third pass still starts on its deadline.</desc>
  <path class="fig-line" d="M14 26 V88"/>
  <rect class="fig-box" x="14" y="36" width="32" height="42"/>
  <text class="t-sm" x="90" y="61.5">sleep</text>
  <text class="t-sm" x="14" y="106">0</text>
  <path class="fig-line" d="M134 26 V88"/>
  <rect class="fig-box fig-box--accent" x="134" y="36" width="80" height="42"/>
  <text class="t-sm" x="234" y="61.5">sleep</text>
  <text class="t-sm" x="134" y="106">1</text>
  <path class="fig-line" d="M254 26 V88"/>
  <rect class="fig-box" x="254" y="36" width="32" height="42"/>
  <text class="t-sm" x="330" y="61.5">sleep</text>
  <text class="t-sm" x="254" y="106">2</text>
  <path class="fig-line" d="M374 26 V88"/>
  <rect class="fig-box" x="374" y="36" width="32" height="42"/>
  <text class="t-sm" x="374" y="106">3 ms</text>
  <text x="30" y="16">pass</text>
  <text class="t-accent" x="174" y="16">slow pass</text>
</svg>
<figcaption>A slow pass shortens the sleep after it. The next pass still starts on time.</figcaption>
</figure>

A pass that runs past one or more deadlines is followed by the next pass at once. The
missed deadlines are skipped, so there is no burst of passes to catch up.

With `--rate 0` or `--rate max` there are no deadlines, and Chronon does not sleep at all.

With `--subprocesses`, a background thread also looks for new child processes and
starts a child profiler for each one. See
[Subprocess Tracking](subprocess-tracking.md).

The rest of this page is about the middle step: sampling the threads.

---

## Finding threads and reading their state

Each pass begins at the `InterpreterState` that Chronon located during
[attach](process-lifecycle.md#locating-the-interpreter). Its `threads_head` field
points to the first `PyThreadState`, and each thread state has a `next` pointer to
another one. Chronon follows this list. For each thread it makes one cross-process
read, which covers the start of the thread state up to the last field it needs. That
includes `current_frame`, where the call stack starts.

<figure class="chr-fig">
<svg viewBox="0 0 360 306" role="img" aria-labelledby="thread-list-title thread-list-desc">
  <title id="thread-list-title">Chronon follows the list of threads</title>
  <desc id="thread-list-desc">The threads_head field of the InterpreterState points to thread 1. The next field of thread 1 points to thread 2, and the next field of thread 2 points to thread 3. The current_frame field of each thread points to its call stack.</desc>
  <rect class="fig-box" x="5" y="16" width="140" height="34" rx="4"/>
  <text class="t-mono" x="75" y="37.5">InterpreterState</text>
  <text class="t-sm" x="310" y="96">call stacks</text>
  <path class="fig-line" d="M75 50 V91.1" marker-end="url(#arrow)"/>
  <text class="t-mono t-start" x="85" y="74">threads_head</text>
  <rect class="fig-box fig-box--accent" x="10" y="92" width="130" height="34" rx="4"/>
  <text x="75" y="113.5">thread 1</text>
  <path class="fig-line" d="M140 109 H261.1" marker-end="url(#arrow)"/>
  <text class="t-mono" x="199" y="99">current_frame</text>
  <rect class="fig-box" x="270" y="104.5" width="80" height="9" rx="2"/>
  <rect class="fig-box" x="270" y="116.5" width="80" height="9" rx="2"/>
  <rect class="fig-box" x="270" y="128.5" width="80" height="9" rx="2"/>
  <path class="fig-line" d="M75 126 V167.1" marker-end="url(#arrow)"/>
  <text class="t-mono t-start" x="85" y="150">next</text>
  <rect class="fig-box fig-box--accent" x="10" y="168" width="130" height="34" rx="4"/>
  <text x="75" y="189.5">thread 2</text>
  <path class="fig-line" d="M140 185 H261.1" marker-end="url(#arrow)"/>
  <text class="t-mono" x="199" y="175">current_frame</text>
  <rect class="fig-box" x="270" y="180.5" width="80" height="9" rx="2"/>
  <rect class="fig-box" x="270" y="192.5" width="80" height="9" rx="2"/>
  <path class="fig-line" d="M75 202 V243.1" marker-end="url(#arrow)"/>
  <text class="t-mono t-start" x="85" y="226">next</text>
  <rect class="fig-box fig-box--accent" x="10" y="244" width="130" height="34" rx="4"/>
  <text x="75" y="265.5">thread 3</text>
  <path class="fig-line" d="M140 261 H261.1" marker-end="url(#arrow)"/>
  <text class="t-mono" x="199" y="251">current_frame</text>
  <rect class="fig-box" x="270" y="256.5" width="80" height="9" rx="2"/>
  <rect class="fig-box" x="270" y="268.5" width="80" height="9" rx="2"/>
  <rect class="fig-box" x="270" y="280.5" width="80" height="9" rx="2"/>
  <rect class="fig-box" x="270" y="292.5" width="80" height="9" rx="2"/>
</svg>
<figcaption>Each thread holds the address of the next one, so Chronon finds them one by one.</figcaption>
</figure>

A process can have more than one interpreter. Embedding applications and the
`concurrent.interpreters` module create subinterpreters, each with its own threads
and, if it was created that way, its own GIL. By default Chronon samples only the main
interpreter. With `--subinterpreters` it also follows the `next` pointers from one
`InterpreterState` to another and gives each interpreter a numeric ID, so that tools
can tell which threads belong to which interpreter.

Before it walks a thread's stack, Chronon determines what the thread is doing. The
answer is stored with the sample, so that viewers can show thread states over time. It also
lets Chronon skip threads that do not match the current profiling mode.

### GIL, CPU, and other status flags

Each thread in a sample has a set of status flags:

| Flag | The thread... | Where it comes from |
|---|---|---|
| **`HAS_GIL`** | holds the Global Interpreter Lock | 3.15 and the patched 3.12 runtime: a field in the thread state. 3.13 and 3.14: the interpreter's `gil_holder_tstate` pointer, compared with the address of the thread state |
| **`ON_CPU`** | is running on a CPU core, or ready to | The operating system, only with `--mode cpu` and `--mode all`. Gecko output always uses `all` |
| **`IN_GC`** | belongs to an interpreter that is collecting garbage | `interpreter->gc.collecting`, so all threads of the interpreter have it at once |
| **`HAS_EXCEPTION`** | is raising or handling an exception | `current_exception` (being raised) or `exc_state.exc_value` (being handled in an `except` block) is not NULL. Only on 3.15 |
| **`GIL_REQUESTED`** | is waiting for the GIL | A field in the thread state. Only on 3.15 and the patched 3.12 runtime |

On free-threaded builds `HAS_GIL` has another meaning; see
[Thread activity without the GIL](#thread-activity-without-the-gil).

`ON_CPU` is the only flag that costs a system call for every thread, because CPython does
not know whether the operating system is running a thread. That is why Chronon sets
it only in the two modes that need it. On Linux, it reads the one-character
state in `/proc/<pid>/task/<tid>/stat`. `R` means running or ready to run, and every
other state, such as `S` (sleeping) or `D` (waiting for I/O), means idle. On macOS, it
calls `proc_pidinfo` with `PROC_PIDTHREADID64INFO` and the kernel thread ID that
CPython stores as `native_thread_id`.

### Profiling mode filtering

`--mode` controls which threads are sampled:

| Mode | Included threads | Use it to see |
|---|---|---|
| `wall` (default) | All | Where time passes, waiting included |
| `cpu` | Those with `ON_CPU` | Where CPU time goes |
| `gil` | Those with `HAS_GIL` | Which code holds the lock |
| `exception` | Those with `HAS_EXCEPTION` (requires Python 3.15) | Where exceptions cost time |
| `all` | All, with every status flag | How thread states change over time |

Chronon skips other threads before it reads their stacks, so a filter also saves the
cost of the walk. On a build with a GIL, `--mode gil` does not even follow the list,
unless you add `--subinterpreters`: it goes directly to the thread that holds the lock.

!!! warning "Thread list safety"
    The target process is still running while Chronon reads its thread
    list. If a thread is being created or destroyed concurrently, the
    `next` pointers may be temporarily inconsistent. Chronon guards
    against infinite loops by enforcing a maximum of 4,096 threads and
    detecting cycles (where a `next` pointer leads back to a thread
    already visited).

---

## Walking the call stack

For each thread that passes the filter, Chronon walks the Python call
stack. The chain of frames shows which functions the thread is executing and where.

### Following the frame chain

The walk starts at the address in `thread_state->current_frame`, which points to the
newest `_PyInterpreterFrame`. Each frame has a `previous` pointer that links to the
caller's frame, forming a chain from the leaf function back to the entry point.
Chronon follows this chain, reading each frame and extracting its data, until it
reaches a NULL pointer, the thread's `base_frame` (which CPython records as the lowest
valid frame of the thread), or a [cached frame](profiling-fast.md#the-frame-cache)
from a previous sample. A walk that passes 1,536 frames is an error.

The figure in [Reading a sample](index.md#reading-a-sample) shows these pointers. All of
them lead into the target's address space, so following them one at a time would cost
a system call per frame, plus more for each code object and string.

Chronon avoids most of that cost because CPython allocates frames in **stack chunks**,
contiguous blocks of memory (16 KiB by default) that hold many frames. Chronon copies
each chunk with one read and then follows the `previous` pointers inside its local
copy. The rest of this section describes the walk one frame at a time, because the
logic is the same; [Profiling Fast](profiling-fast.md#stack-chunks) covers the
copying.

### Which frames to include

Not every frame on the chain represents user code. CPython tags each
frame with an **owner** field that tells the profiler what kind of frame
it is. The possible values are:

| Owner | Value | Included? | Meaning |
|-------|-------|-----------|---------|
| Thread | 0 | Yes | Normal function call on a thread's stack |
| Generator | 1 | Yes | Frame owned by a generator, coroutine, or async generator |
| Frame object | 2 | No | Held alive by a Python reference (`sys._getframe()`) |
| Interpreter | 3 | No | Internal CPython entry frame (named `FRAME_OWNED_BY_CSTACK` in 3.13) |

Thread-owned and generator-owned frames represent real Python code. A generator or
coroutine owns its frame because the frame must survive while the code is suspended.
While it runs, the frame is part of the thread's chain like any other, so the stack of
a running coroutine appears as a chain of generator-owned frames.

Interpreter-owned frames mark the points where C code entered the
bytecode interpreter. CPython creates one each time the eval loop
starts, so a chain has one near the bottom and another wherever a C
function called back into Python. They do not correspond to a function that the user
wrote, so Chronon skips them and does not count an error.

Frame-object-owned frames exist because Python code holds a reference to
the frame object (via `sys._getframe()` or by inspecting a traceback).
These frames are not actively executing on any thread and are skipped.

Chronon also skips frames whose code object pointer is NULL (the frame
is being set up and is not ready yet).

On Python 3.15 and the patched 3.12 runtime, CPython records the frame that
started the current garbage collection. When the walk reaches that frame,
Chronon inserts a synthetic `<GC>` frame above it, so collection time is visible in
the stack. `--no-gc` turns this off.

A chain that ends at a NULL pointer can be complete, or it can be broken because the
target changed it during the walk. The `base_frame` tells the two apart. If the walk
reaches NULL before it reaches `base_frame`, it is **incomplete**. Chronon walks the
stack again, and if every attempt fails, it drops the thread from this pass. A partial
stack would charge time to the wrong callers. With `--no-cache`, Chronon records the
partial stack and still counts the error.

!!! warning "Shortened stacks on Python 3.13 and 3.14"
    Only Python 3.15 and Chronon's patched 3.12 runtime publish `base_frame`. On 3.13
    and 3.14, Chronon records the shortened stack and counts no error. Generators and
    coroutines cause this, because CPython clears a generator frame's `previous`
    pointer when it yields. On 3.15, a generator that yields during the read can be
    missing from the top of the stack. For programs that use generators heavily, use
    `--blocking` on every version.
    [Blocking vs Non-blocking](blocking-mode.md#non-blocking-mode-the-default) shows a
    measured example.

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 360 212" role="img" aria-labelledby="generator-title generator-desc">
  <title id="generator-title">A generator lets go of its caller</title>
  <desc id="generator-desc">The generator numbers is linked to main, and main to module. Chronon has found numbers and will read it, and the sample is still empty. Then numbers yields, and its link to main goes away. Chronon reads numbers, whose previous pointer is now NULL, so main and module are missing in the sample.</desc>
  <text class="t-title t-start" x="10" y="14">YOUR PROGRAM</text>
  <text class="t-title t-start" x="220" y="14">SAMPLE</text>
  <rect class="fig-box" x="10" y="30" width="130" height="34" rx="4"/>
  <text class="t-mono" x="75" y="51.5">numbers()</text>
  <rect class="fig-box" x="10" y="100" width="130" height="34" rx="4"/>
  <text class="t-mono" x="75" y="121.5">main()</text>
  <rect class="fig-box" x="10" y="170" width="130" height="34" rx="4"/>
  <text class="t-mono" x="75" y="191.5">&lt;module&gt;</text>
  <path class="fig-line" d="M75 134 V169.1" marker-end="url(#arrow)"/>
  <g class="fig-out-2">
    <path class="fig-line" d="M75 64 V99.1" marker-end="url(#arrow)"/>
  </g>
  <g class="fig-in-2">
    <path class="fig-line fig-line--cross" d="M69 76 L81 88 M81 76 L69 88"/>
    <text class="t-mono t-warn t-start" x="92" y="86">yield</text>
  </g>
  <g class="fig-out-3">
    <rect class="fig-box fig-box--muted" x="220" y="30" width="130" height="34" rx="4"/>
  </g>
  <g class="fig-in-3">
    <path class="fig-line fig-line--accent" d="M140 47 H217.1" marker-end="url(#arrow-accent)"/>
    <text class="t-accent" x="178" y="37">reads</text>
    <rect class="fig-box fig-box--accent" x="220" y="30" width="130" height="34" rx="4"/>
    <text class="t-mono" x="285" y="51.5">numbers()</text>
    <text class="t-mono t-warn" x="285" y="86">previous: NULL</text>
  </g>
  <g class="fig-in-4">
    <rect class="fig-box fig-box--muted" x="220" y="100" width="130" height="34" rx="4"/>
    <text class="t-sm" x="285" y="121.5">missing</text>
    <rect class="fig-box fig-box--muted" x="220" y="170" width="130" height="34" rx="4"/>
    <text class="t-sm" x="285" y="191.5">missing</text>
  </g>
</svg>
<figcaption>The generator yields just before Chronon reads it. Its link to <code>main()</code> is gone, so the callers are missing.</figcaption>
</figure>

### Reading code objects and strings

Each included frame points to a `PyCodeObject` via its `f_executable` field. This is
where the function's metadata lives. Chronon reads the code object struct and extracts
four things: `co_qualname` (the function's qualified name, e.g., `MyClass.my_method`),
`co_filename` (the source file path), `co_firstlineno` (the line where the function is
defined), and `co_linetable` (a compressed table for resolving bytecode offsets to
source locations).

The function name and filename are Python `str` objects stored in the
target's memory as `PyUnicodeObject` structs. Reading one means first
reading the object header to determine the string's length and encoding,
then reading the character data and converting it to UTF-8. For compact
ASCII strings (the common case for code identifiers and file paths), the
character data sits immediately after the object header.

A new code object therefore takes seven reads, which makes this one of the most
expensive parts of sampling. Chronon does it once for each code object and keeps the
result in a [cache](profiling-fast.md#the-code-object-cache):

<figure class="chr-fig">
<svg viewBox="0 0 420 254" role="img" aria-labelledby="code-object-title code-object-desc">
  <title id="code-object-title">The seven reads for one code object</title>
  <desc id="code-object-desc">The first read takes the code object of the function total. Its fields co_qualname, co_filename and co_linetable point to three other objects. Each of them takes two reads, one for the length and one for the contents.</desc>
  <rect class="fig-box" x="10" y="8" width="154" height="238" rx="5"/>
  <text class="t-start" x="22" y="33">code object</text>
  <text class="t-accent t-end" x="154" y="32.5">read 1</text>
  <text class="t-mono t-start" x="22" y="87">co_qualname</text>
  <path class="fig-line" d="M164 82 H212.5" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="214" y="55" width="196" height="54" rx="5"/>
  <path class="fig-line fig-line--faint" d="M214 82 H410"/>
  <text class="t-sm t-start" x="226" y="73">length 5</text>
  <text class="t-accent t-end" x="400" y="73">read 2</text>
  <text class="t-mono t-start" x="226" y="100.5">total</text>
  <text class="t-accent t-end" x="400" y="100">read 3</text>
  <text class="t-mono t-start" x="22" y="155">co_filename</text>
  <path class="fig-line" d="M164 150 H212.5" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="214" y="123" width="196" height="54" rx="5"/>
  <path class="fig-line fig-line--faint" d="M214 150 H410"/>
  <text class="t-sm t-start" x="226" y="141">length 12</text>
  <text class="t-accent t-end" x="400" y="141">read 4</text>
  <text class="t-mono t-start" x="226" y="168.5">/app/shop.py</text>
  <text class="t-accent t-end" x="400" y="168">read 5</text>
  <text class="t-mono t-start" x="22" y="223">co_linetable</text>
  <path class="fig-line" d="M164 218 H212.5" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="214" y="191" width="196" height="54" rx="5"/>
  <path class="fig-line fig-line--faint" d="M214 218 H410"/>
  <text class="t-sm t-start" x="226" y="209">length 21</text>
  <text class="t-accent t-end" x="400" y="209">read 6</text>
  <text class="t-mono t-start" x="226" y="236.5">80 00 d8 ...</text>
  <text class="t-accent t-end" x="400" y="236">read 7</text>
</svg>
<figcaption>Seven reads: the code object, then the length and the contents of each object it points to.</figcaption>
</figure>

### Resolving line numbers

The function name says where a thread is. The line number says what it is doing there.
The frame's `instr_ptr` points at the current bytecode instruction. Chronon subtracts the
address where the function's bytecode starts, the code object's `co_code_adaptive`, and
looks up the resulting offset in the line table, `co_linetable`.

The line table is a compact byte array. CPython documents its layout in
[Code objects](https://github.com/python/cpython/blob/main/InternalDocs/code_objects.md#format-of-the-locations-table).
It encodes a sequence of entries, each covering a range of bytecode instructions and
mapping them to a source position (start line, end line, start column, end column).
The entries use a variable-length encoding: short forms for the common case (same
line, small column ranges), and a long form for everything else. Chronon scans through
the table entry by entry, accumulating bytecode offsets, until it finds the entry that
covers the frame's offset.

<figure class="chr-fig">
<svg viewBox="0 0 420 230" role="img" aria-labelledby="line-table-title line-table-desc">
  <title id="line-table-title">From an instruction pointer to a source line</title>
  <desc id="line-table-desc">The line table divides the bytecode of a function into ranges, for the lines 4, 5, 6 and 7. The instruction pointer is at an instruction in the range of line 6, which is print(result).</desc>
  <text class="t-start" x="20" y="24">bytecode</text>
  <text class="t-mono t-accent t-end" x="271" y="24">instr_ptr</text>
  <rect class="fig-box" x="20" y="38" width="380" height="34"/>
  <path class="fig-line fig-line--faint" d="M37.3 38 V72"/>
  <path class="fig-line fig-line--faint" d="M54.5 38 V72"/>
  <path class="fig-line fig-line--faint" d="M158.2 38 V72"/>
  <path class="fig-line fig-line--faint" d="M175.5 38 V72"/>
  <path class="fig-line fig-line--faint" d="M365.5 38 V72"/>
  <path class="fig-line fig-line--faint" d="M382.7 38 V72"/>
  <rect class="fig-box fig-box--accent" x="279.1" y="38" width="69.1" height="34"/>
  <path class="fig-line fig-line--faint" d="M261.8 38 V72"/>
  <text class="t-start" x="20" y="108">line table</text>
  <rect class="fig-box" x="20" y="118" width="17.3" height="34"/>
  <text class="t-mono" x="28.65" y="140">4</text>
  <rect class="fig-box" x="37.3" y="118" width="138.2" height="34"/>
  <text class="t-mono" x="106.4" y="140">5</text>
  <rect class="fig-box" x="365.5" y="118" width="34.5" height="34"/>
  <text class="t-mono" x="382.75" y="140">7</text>
  <rect class="fig-box fig-box--accent" x="175.5" y="118" width="190" height="34"/>
  <text class="t-mono" x="270.5" y="140">6</text>
  <path class="fig-line fig-line--accent" d="M279.1 10 V36.5" marker-end="url(#arrow-accent)"/>
  <path class="fig-line fig-line--accent" d="M313.6 72 V116.5" marker-end="url(#arrow-accent)"/>
  <path class="fig-line fig-line--accent" d="M313.6 152 V182.5" marker-end="url(#arrow-accent)"/>
  <rect class="fig-box fig-box--accent" x="140" y="184" width="260" height="38" rx="5"/>
  <text class="t-sm t-start" x="154" y="208">line 6</text>
  <text class="t-mono t-start" x="214" y="208">print(result)</text>
</svg>
<figcaption>The position of <code>instr_ptr</code> in the bytecode picks one range of the line table, which gives the line.</figcaption>
</figure>

!!! tip "Location caching"
    Scanning the line table of a large function takes time. Chronon caches the result
    for each `(code_object_address, bytecode_offset)` pair, so a sample at an
    instruction that was seen before needs no scan.

---

## When reads fail

The target keeps running while Chronon reads its memory. It can push or pop frames,
create or destroy threads, or free memory between any two reads. Chronon expects
this and treats it as a normal outcome of a read.

The most common result is a **torn stack**: a snapshot whose frames do not belong
together, because the target changed its frame chain during the walk. For example,
Chronon reads frame A and follows its `previous` pointer, but the target has already
returned from that function and the pointer now leads somewhere invalid. The read
fails, or the walk is incomplete.

Chronon then reads the interpreter state and the thread state again and starts a new
walk, up to 8 attempts in total for each thread in a pass. If the last one fails too, it
continues with the next thread. None of these failures stops the profiler.

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 360 196" role="img" aria-labelledby="failed-walk-title failed-walk-desc">
  <title id="failed-walk-title">Why a walk fails</title>
  <desc id="failed-walk-desc">The program is in parse, called by load, called by main. Chronon copies parse, and the previous pointer in the copy points to load. Then parse and load return, so the pointer leads to a call that is over.</desc>
  <text class="t-title t-start" x="10" y="14">YOUR PROGRAM</text>
  <text class="t-title t-start" x="220" y="14">CHRONON'S COPY</text>
  <rect class="fig-box fig-box--muted" x="10" y="30" width="130" height="34" rx="4"/>
  <rect class="fig-box fig-box--muted" x="10" y="92" width="130" height="34" rx="4"/>
  <rect class="fig-box" x="10" y="154" width="130" height="34" rx="4"/>
  <text class="t-mono" x="75" y="175.5">main()</text>
  <g class="fig-in-3">
    <text class="t-sm" x="75" y="51.5">returned</text>
    <text class="t-sm" x="75" y="113.5">returned</text>
  </g>
  <g class="fig-out-3">
    <rect class="fig-mask" x="10" y="30" width="130" height="34" rx="4"/>
    <rect class="fig-box" x="10" y="30" width="130" height="34" rx="4"/>
    <text class="t-mono" x="75" y="51.5">parse()</text>
    <path class="fig-line" d="M75 64 V91.1" marker-end="url(#arrow)"/>
    <rect class="fig-mask" x="10" y="92" width="130" height="34" rx="4"/>
    <rect class="fig-box" x="10" y="92" width="130" height="34" rx="4"/>
    <text class="t-mono" x="75" y="113.5">load()</text>
    <path class="fig-line" d="M75 126 V153.1" marker-end="url(#arrow)"/>
  </g>
  <g class="fig-only-1">
    <path class="fig-line fig-line--accent" d="M140 47 H217.1" marker-end="url(#arrow-accent)"/>
    <text class="t-accent" x="178" y="37">reads</text>
  </g>
  <g class="fig-in-1">
    <rect class="fig-box fig-box--accent" x="220" y="30" width="130" height="34" rx="4"/>
    <text class="t-mono" x="285" y="51.5">parse()</text>
  </g>
  <g class="fig-in-2">
    <path class="fig-line fig-line--accent" d="M285 64 V109 H142.9" marker-end="url(#arrow-accent)"/>
    <text class="t-mono" x="230" y="99">previous</text>
  </g>
  <g class="fig-in-4">
    <rect class="fig-mask" x="166" y="99" width="24" height="20"/>
    <path class="fig-line fig-line--cross" d="M172 103 L184 115 M184 103 L172 115"/>
  </g>
</svg>
<figcaption>The program does not wait. When Chronon looks for the caller of <code>parse()</code>, that call is over.</figcaption>
</figure>

A NULL code object pointer (a frame that is being set up) or a NULL `current_frame` (a
thread without Python frames) is a normal state and is not counted as an error.

The number of failed walks depends on how fast the target pushes and pops frames. A
thread that blocks or runs in one loop rarely causes one; code that makes many very
short calls causes more. Check the count with `--show-stats`.

### Blocking mode

If too many walks fail, `--blocking` prevents a thread from running while its stack is
read, at the cost of short pauses. `--native` stops threads as well, because it
needs their registers. See [Blocking vs Non-blocking](blocking-mode.md) for how both
work and when to use them.

### Caches and staleness

[Caches](profiling-fast.md) keep Chronon from reading the same data twice, but a
cached code object can become wrong. When CPython destroys a code object, for example
after a module is reloaded, a new one can take over its address.

CPython reports this through a **generation counter** in the interpreter state, which
increments whenever a code object is destroyed. It exists on Python 3.14+ and the
patched 3.12 runtime. Chronon reads the counter on every pass. If it changed,
Chronon clears the whole code object cache and fills it again during later walks.

Free-threaded Python has a second generation counter for the
thread-local bytecode cache (TLBC), which changes when threads are
created or destroyed. Chronon checks this counter separately and
invalidates its TLBC cache when it changes. Both kinds of change are rare once a
program has loaded its modules and started its threads.

### Error statistics

Chronon tracks detailed error statistics during sampling, broken down by error type
(failed chunk, frame, code object, and thread state reads, broken or incomplete frame
chains, and others). The `--show-stats` flag displays these at the end of profiling,
so you can see how many samples were lost and why.

---

## Free-threaded Python

Free-threaded Python (the `--disable-gil` builds available from Python
3.13+) removes the Global Interpreter Lock, so several threads can execute
Python bytecode at the same time. This changes how Chronon decides that a
thread is active and how it finds the line that a thread is executing. The
`free_threaded` flag in the debug offsets tells it which kind of build it reads.

### Thread activity without the GIL

In a standard GIL build, checking whether a thread is "active" is straightforward:
does it hold the GIL? In a free-threaded build there is no GIL, so Chronon reads the
thread's `status` field instead and checks bit 4, the `active` bit of CPython's
`_status` field. CPython sets this bit when a thread attaches to the interpreter,
which a thread must do to run Python code. A thread without it is detached (suspended,
waiting for I/O, or otherwise not running Python code).

This replaces the GIL holder check entirely: the `HAS_GIL` status flag is repurposed
to mean "thread is actively attached" rather than "thread holds the GIL." The
`GIL_REQUESTED` flag is never set for free-threaded builds, since there is no lock to
request.

The GIL profiling mode (`--mode gil`) therefore includes every attached
thread of a free-threaded program, which can be more than one per pass:

<figure class="chr-fig">
<svg viewBox="0 0 420 268" role="img" aria-labelledby="two-builds-title two-builds-desc">
  <title id="two-builds-title">Two threads in two builds of Python</title>
  <desc id="two-builds-desc">In a standard build, two threads run Python code in turns, and one pass finds only thread 1 running. In a free-threaded build both run all the time, and the pass finds both.</desc>
  <text class="t-sm" x="290" y="16">one pass</text>
  <rect class="fig-panel" x="4" y="26" width="412" height="114" rx="10"/>
  <text class="t-title t-start" x="20" y="52">STANDARD BUILD</text>
  <text class="t-start" x="20" y="83.5">Thread 1</text>
  <rect class="fig-dot fig-dot--quiet" x="104" y="70" width="70" height="18" rx="2"/>
  <rect class="fig-dot fig-dot--quiet" x="244" y="70" width="80" height="18" rx="2"/>
  <text class="t-start" x="20" y="117.5">Thread 2</text>
  <rect class="fig-dot fig-dot--quiet" x="174" y="104" width="70" height="18" rx="2"/>
  <rect class="fig-dot fig-dot--quiet" x="324" y="104" width="72" height="18" rx="2"/>
  <rect class="fig-panel" x="4" y="150" width="412" height="114" rx="10"/>
  <text class="t-title t-start" x="20" y="176">FREE-THREADED BUILD</text>
  <text class="t-start" x="20" y="207.5">Thread 1</text>
  <rect class="fig-dot fig-dot--quiet" x="104" y="194" width="292" height="18" rx="2"/>
  <text class="t-start" x="20" y="241.5">Thread 2</text>
  <rect class="fig-dot fig-dot--quiet" x="104" y="228" width="292" height="18" rx="2"/>
  <path class="fig-line fig-line--accent" d="M290 22 V264"/>
  <circle class="fig-dot" cx="290" cy="79" r="6"/>
  <circle class="fig-box fig-mask" cx="290" cy="113" r="6"/>
  <circle class="fig-dot" cx="290" cy="203" r="6"/>
  <circle class="fig-dot" cx="290" cy="237" r="6"/>
</svg>
<figcaption>With <code>--mode gil</code>, a pass keeps one thread of a standard build, and both threads of a free-threaded one.</figcaption>
</figure>

CPU mode still works normally, using the OS-level thread state to filter for threads
that are running on a CPU core.

### Pointer tagging

From Python 3.14, interpreter frames hold tagged references (`_PyStackRef`), whose low
bits carry reference-counting information. This affects the `f_executable` field,
which points to the code object. Both standard and free-threaded builds use these
tags, but the tag of a code object is normally 0 in a standard build and 1 in a
free-threaded one. In Python 3.13 the field is a plain pointer. With a tag of 1 left in,
each field would be read one byte too late. Chronon clears the low
two bits of every code object address, on every version and build (a bitwise AND with
`~0b11`).

### Thread-local bytecode caches (TLBC)

In standard CPython, all threads share the same bytecode array for a given code
object. When Chronon reads a frame's `instr_ptr` and wants to compute the bytecode
offset (needed for line number resolution), it subtracts the code object's
`co_code_adaptive` address from the instruction pointer. The result is a byte offset
into the shared bytecode, which the line table can then map to a source location.

Free-threaded Python (starting with 3.14t) changes this. To avoid data races during
bytecode specialization (where the interpreter rewrites bytecode instructions at
runtime to optimize hot paths), each thread gets its own copy of the bytecode. These
copies are stored in a **thread-local bytecode cache (TLBC)**: an array of pointers
attached to each code object via the `co_tlbc` field. Each thread has a TLBC index
(stored in the frame's `tlbc_index` field), and the entry at that index in the array
points to that thread's private bytecode copy:

<figure class="chr-fig">
<svg viewBox="0 0 360 218" role="img" aria-labelledby="thread-bytecode-title thread-bytecode-desc">
  <title id="thread-bytecode-title">Each thread has its own copy of the bytecode</title>
  <desc id="thread-bytecode-desc">Both threads run the same bytecode, and both are at the add instruction. In copy 1, which belongs to thread 1, it is adapted to integers, and in copy 2 to strings. Each offset goes from the start of the copy to the instruction pointer, and the two are equal.</desc>
  <rect class="fig-box" x="10" y="40" width="84" height="34" rx="4"/>
  <text x="52" y="61.5">thread 1</text>
  <path class="fig-line" d="M94 57 H129.1" marker-end="url(#arrow)"/>
  <text class="t-start" x="130" y="30">copy 1</text>
  <rect class="fig-box" x="130" y="40" width="55" height="34"/>
  <text x="157.5" y="61.5">load</text>
  <rect class="fig-box" x="185" y="40" width="55" height="34"/>
  <text x="212.5" y="61.5">load</text>
  <rect class="fig-box" x="240" y="40" width="55" height="34"/>
  <text x="267.5" y="61.5">add int</text>
  <rect class="fig-box" x="295" y="40" width="55" height="34"/>
  <text x="322.5" y="61.5">return</text>
  <path class="fig-line fig-line--accent" d="M240 16 V39.1" marker-end="url(#arrow-accent)"/>
  <text class="t-mono t-accent t-start" x="248" y="30">instr_ptr</text>
  <path class="fig-line fig-line--accent" d="M130 80 V87 H240 V80"/>
  <text x="185" y="103">offset</text>
  <rect class="fig-box" x="10" y="146" width="84" height="34" rx="4"/>
  <text x="52" y="167.5">thread 2</text>
  <path class="fig-line" d="M94 163 H129.1" marker-end="url(#arrow)"/>
  <text class="t-start" x="130" y="136">copy 2</text>
  <rect class="fig-box" x="130" y="146" width="55" height="34"/>
  <text x="157.5" y="167.5">load</text>
  <rect class="fig-box" x="185" y="146" width="55" height="34"/>
  <text x="212.5" y="167.5">load</text>
  <rect class="fig-box" x="240" y="146" width="55" height="34"/>
  <text x="267.5" y="167.5">add str</text>
  <rect class="fig-box" x="295" y="146" width="55" height="34"/>
  <text x="322.5" y="167.5">return</text>
  <path class="fig-line fig-line--accent" d="M240 122 V145.1" marker-end="url(#arrow-accent)"/>
  <text class="t-mono t-accent t-start" x="248" y="136">instr_ptr</text>
  <path class="fig-line fig-line--accent" d="M130 186 V193 H240 V186"/>
  <text x="185" y="209">offset</text>
</svg>
<figcaption>Both threads are at the same instruction, but in different copies. The offset is the same only when Chronon measures it from the start of the thread's own copy.</figcaption>
</figure>

When Chronon encounters a frame in a free-threaded build, it reads the
frame's TLBC index, looks up the corresponding entry in the code
object's `co_tlbc` array, and uses that pointer as the bytecode base
address. The offset computation becomes `instr_ptr - co_tlbc[tlbc_index]`
instead of the usual `instr_ptr - co_code_adaptive`. Index 0 is the shared
`co_code_adaptive` bytecode, so it needs no lookup. If the TLBC lookup
fails (for instance, because the array entry is NULL, meaning the thread
has not used this code object yet), Chronon falls back to the shared
`co_code_adaptive` address.

The TLBC array itself is read from the target's memory: first a size
word (how many slots the array has), then the array of pointers. Because
reading this array for every frame would be expensive, Chronon caches it.
The cache is invalidated when the interpreter's TLBC generation counter
changes, which happens when threads are created or destroyed (since
thread indices can be reused after a thread exits). See
[Finding the bytecode copy](profiling-fast.md#finding-the-bytecode-copy) for the cache.

Python 3.13t has no thread-local bytecode caches, so there Chronon uses the shared
bytecode, as in a standard build.

---

## Putting it all together

After walking every thread's frame chain and resolving each frame's
function name, filename, and line number, Chronon has one sample per thread:
a stack trace with status flags and a timestamp. With `--mode all` on
Python 3.15, one pass might produce this (simplified; the newest frame is first):

```
Thread 140234 [HAS_GIL, ON_CPU]
  validate_input     /app/validators.py:42
  process_request    /app/handlers.py:118
  handle_connection  /app/server.py:67
  main               /app/server.py:12

Thread 140235 [GIL_REQUESTED]
  acquire_lock       /app/pool.py:33
  get_connection     /app/pool.py:89
  process_request    /app/handlers.py:105
  handle_connection  /app/server.py:67
  main               /app/server.py:12
```

The first thread is computing. The second waits for the GIL that the first one holds.

Chronon passes these samples to the collector of the selected
[output format](../guide/concepts.md#output-formats), for example the
[binary format](binary-format.md), and sleeps until the next pass is due.
