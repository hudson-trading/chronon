---
title: "Python API How-To Guides"
description: "Python recipes to find slow lines, diagnose GIL contention, compare two profiles, stream live samples, and check for regressions in CI."
---

# Python API How-To Guides

These recipes use the Python API to capture profiles, find slow code,
compare runs, and watch a live process. Each one stands alone, so jump to the
one that matches your problem.

If you have not used the API before, start with the [Tutorial](tutorial.md),
which follows one workflow from capture to analysis. The
[Reference](reference.md) lists every signature, and
[Concepts](concepts.md) explains how the pieces fit together.

## The example program

The recipes profile a program whose PID is `12345` and whose code is in
`my_module.py`. Replace both with your own. To try the recipes first, save this
program as `my_module.py`:

```python
import os
import threading
import time
import zlib


def parse(rows):
    return [int(row) ** 2 % 9973 for row in rows]


def process_batch(rows):
    text = ",".join(str(value) for value in parse(rows))
    return zlib.compress(text.encode(), level=9)


def fetch_rows():
    time.sleep(0.005)  # stands in for a network call
    return [str(n) for n in range(20_000)]


def worker():
    while True:
        process_batch(fetch_rows())


print(f"PID {os.getpid()}", flush=True)
for _ in range(3):
    threading.Thread(target=worker, daemon=True).start()
worker()
```

Run it in a second terminal with `python3 my_module.py`, using Python 3.13 or
newer. It prints its PID and works until you press Ctrl+C. Four threads each
wait for data, format it as text (which holds the GIL), and compress it (which
releases the GIL).

Unless a recipe says otherwise, the sample outputs on this page come from this
program on Python 3.14. Your numbers will differ.

---

## How to profile a process from a Python script

You want to capture a running Python process from Python code, or start a
program and profile it.

**If you already know the PID**, from `ps`, `pgrep`, or your process manager:

```python
import chronon

job = chronon.profile_process(
    pid=12345,
    output_path="profile.bin",
    duration_secs=10.0,
)
result = job.wait(timeout=30.0)
print(f"Collected {result.sample_count} samples in {result.duration_secs:.1f}s")
```

```
Collected 35508 samples in 10.0s
```

`profile_process()` attaches to the target, starts a background sampling
thread, and returns a `ProfileProcessJob` without waiting for the capture to
finish. `wait()` blocks until it does and returns a `ProfileRunResult` with the
sample count, duration, and output path. If the target exits early, the job
still finishes normally, with the samples collected so far.

The capture is a series of [ticks](concepts.md#what-sample_count-means). At each
tick, Chronon passes over all the threads and records one sample for each, so
four threads give four samples per tick.

Keep a reference to the job until you have called `wait()`. If the job object
is garbage collected, its capture stops.

The binary file holds the stacks, the status flags, the target's Python version,
and the sample interval, so you can copy it to another machine and analyze it
there with a compatible Chronon version. The default `SamplingMode.All` does not
collect CPU state. For CPU percentages, see
[CPU-bound or I/O-bound](#how-to-understand-whether-your-code-is-cpu-bound-or-io-bound).

**If you start the target yourself**, as a test harness, benchmark runner, or
CI job does, wait until its interpreter is ready before you attach:

```python
import subprocess
import sys
import time

import chronon

proc = subprocess.Popen([sys.executable, "my_module.py"])

for _ in range(50):  # up to 5 seconds
    if chronon.is_python_process(proc.pid):
        break
    time.sleep(0.1)
else:
    raise RuntimeError("Target never became a Python process")

job = chronon.profile_process(
    pid=proc.pid,
    output_path="profile.bin",
    duration_secs=10.0,
)
result = job.wait(timeout=30.0)
proc.terminate()  # use proc.wait() if the program ends by itself
```

The loop is needed because Chronon reads CPython's internal data structures,
which do not exist until the interpreter has started.

**If you need higher resolution**, lower the sample interval:

```python
job = chronon.profile_process(
    pid=12345,
    output_path="profile.bin",
    duration_secs=10.0,
    sample_interval_us=100,
)
result = job.wait(timeout=30.0)
```

The interval is the pause between two ticks, in microseconds. The operating
system wakes the profiler a little late, and the tick itself takes time. Both
come on top: for the example program, the default of 1000 gives about 900 ticks
per second, and 100 gives about 5,700.

<figure class="chr-fig">
<svg viewBox="0 0 420 158" role="img" aria-labelledby="sample-interval-title sample-interval-desc">
  <title id="sample-interval-title">The interval is only the pause between two ticks</title>
  <desc id="sample-interval-desc">Two rows on one time scale. With sample_interval_us=1000, one pause of 1000 microseconds is followed by a short extra time, which gives 900 ticks per second. With 100, each pause of 100 microseconds is followed by an extra time almost as long, which gives 5,700 ticks per second.</desc>
  <text class="t-mono t-start" x="4" y="16">sample_interval_us=1000</text>
  <text class="t-end" x="416" y="16">900 ticks per second</text>
  <rect class="fig-box fig-box--accent" x="4" y="26" width="370" height="40" rx="3"/>
  <rect class="fig-panel fig-panel--strong" x="374" y="26" width="41.07" height="40" rx="3"/>
  <text x="189" y="50.5">pause, 1000 µs</text>
  <text class="t-sm" x="394.5" y="50.5">extra</text>
  <text class="t-mono t-start" x="4" y="104">sample_interval_us=100</text>
  <text class="t-end" x="416" y="104">5,700 ticks per second</text>
  <rect class="fig-box fig-box--accent" x="4" y="114" width="37" height="40" rx="3"/>
  <rect class="fig-panel fig-panel--strong" x="41" y="114" width="27.7" height="40" rx="3"/>
  <text x="22.5" y="138.5">100</text>
  <rect class="fig-box fig-box--accent" x="68.8" y="114" width="37" height="40" rx="3"/>
  <rect class="fig-panel fig-panel--strong" x="105.8" y="114" width="27.7" height="40" rx="3"/>
  <text x="87.2" y="138.5">100</text>
  <rect class="fig-box fig-box--accent" x="133.5" y="114" width="37" height="40" rx="3"/>
  <rect class="fig-panel fig-panel--strong" x="170.5" y="114" width="27.7" height="40" rx="3"/>
  <text x="152" y="138.5">100</text>
  <rect class="fig-box fig-box--accent" x="198.2" y="114" width="37" height="40" rx="3"/>
  <rect class="fig-panel fig-panel--strong" x="235.2" y="114" width="27.7" height="40" rx="3"/>
  <text x="216.8" y="138.5">100</text>
  <rect class="fig-box fig-box--accent" x="263" y="114" width="37" height="40" rx="3"/>
  <rect class="fig-panel fig-panel--strong" x="300" y="114" width="27.7" height="40" rx="3"/>
  <text x="281.5" y="138.5">100</text>
  <rect class="fig-box fig-box--accent" x="327.8" y="114" width="37" height="40" rx="3"/>
  <rect class="fig-panel fig-panel--strong" x="364.8" y="114" width="27.7" height="40" rx="3"/>
  <text x="346.2" y="138.5">100</text>
</svg>
<figcaption>The extra time is for the wake-up and the tick. It hardly shows at 1000, but takes almost half at 100.</figcaption>
</figure>

Shorter intervals produce larger files and more work for the profiler, so start
with the default and lower it only when your analysis needs finer time
resolution.

!!! tip "If the capture fails or is empty"

    A `PermissionError` means that the operating system does not let you
    inspect the target. See
    [Platform permissions](../guide/how-to.md#how-to-set-up-platform-permissions).

    If `result.sample_count` is zero, either the target exited at once or no
    thread matched the sampling mode. For example, `SamplingMode.Exception`
    needs a Python 3.15 target and collects nothing from older versions.

---

## How to profile the current process

You want to profile a block of code from inside the program that runs it, for
example in a benchmark or a test. Wrap the block in `profile_self()`:

```python
import time
import chronon

with chronon.profile_self("self.bin") as job:
    deadline = time.monotonic() + 1.0
    while time.monotonic() < deadline:
        _ = sum(range(10000))

# After the context manager exits, the file is ready
profile = chronon.read_profile("self.bin")
print(f"Captured {profile.sample_count} samples")
```

On exit, `profile_self()` stops the capture and waits until the file is
written. It has no time limit unless you pass `duration_secs`. The context
variable is a `ProfileProcessJob`, which you can poll, snapshot, or cancel
early.

The capture includes all the threads of the process. To count only the thread that
ran the block, keep the samples whose `thread_id` equals
`threading.get_native_id()` in that thread.

On Linux, leave `native` and `blocking` at `False`. Both need ptrace, and the
kernel does not permit a process to ptrace its own threads, so either option
raises `PermissionError`. To use them on this program, capture it from a
separate process.

---

## How to cancel a running profile early

You want to set a long time limit but stop as soon as a condition is met.
Call `cancel()`, then `wait()`:

```python
import time
import chronon

job = chronon.profile_process(12345, "out.bin", duration_secs=300.0)

time.sleep(2.0)  # your own condition goes here
job.cancel()
result = job.wait(timeout=10.0)
print(f"State: {job.poll()}, samples: {result.sample_count}")
```

```
State: JobState.Cancelled, samples: 7436
```

`cancel()` only requests the stop. `wait()` returns once the profiler has
written the data collected so far, and the file is then complete and loadable.

---

## How to find out why your program is slow

You have a profile and want to know where the time went. Iterate over its
samples and count what you care about. A line that appears in 30% of the
samples accounts for about 30% of the sampled thread time.

### Self time: finding the expensive lines

Self time counts only the **leaf frame** of each sample: the function that was
running at that moment, without its callers.

```python
import chronon
from collections import Counter

profile = chronon.read_profile("profile.bin")
self_counts = Counter()

for sample in profile:
    if len(sample) == 0:
        continue
    leaf = sample[0]
    if "my_module.py" in leaf.file:
        self_counts[leaf.line] += 1

print("Hottest lines (self time):")
for line, count in self_counts.most_common(5):
    print(f"  line {line:4d}: {count / profile.sample_count:6.1%} self")
```

```
Hottest lines (self time):
  line   13:  48.8% self
  line   17:  29.8% self
  line   12:   9.5% self
  line    8:   6.8% self
  line   18:   3.9% self
```

Line 13, the `zlib.compress()` call, costs the most. Line 17 comes second
although it only sleeps, because the default capture measures elapsed time and
that includes waiting. To drop the waiting from the profile,
[capture on-CPU samples only](#how-to-understand-whether-your-code-is-cpu-bound-or-io-bound).

A Python-only capture charges time inside a C extension to the Python line that
called it, as on line 13. To see inside the extension,
[capture native frames](#how-to-profile-code-that-uses-c-extensions) too.

!!! note "From percentages to seconds"

    `profile.sample_interval_us` is the interval you requested. The real one is
    longer, and with `native=True` or `blocking=True` it can be several times
    longer. Chronon stores the measured average, in nanoseconds, as a label.
    Multiply a count by it to estimate seconds:

    ```python
    interval_ns = float(profile.labels["chronon.sample_interval_ns"])
    for line, count in self_counts.most_common(5):
        print(f"  line {line:4d}: {count * interval_ns / 1e9:.2f}s")
    ```

    These are thread-seconds: four busy threads add up to four seconds for
    each second of capture.

### Cumulative time: finding the expensive calls

Cumulative time gives credit to every line on the stack, so it also shows which
calls lead to the expensive code:

```python
cumulative = Counter()
for sample in profile:
    # A set, so that recursion counts a line once per sample
    lines = {frame.line for frame in sample if "my_module.py" in frame.file}
    cumulative.update(lines)

print("Cumulative time:")
for line, count in cumulative.most_common(5):
    print(f"  line {line:4d}: {count / profile.sample_count:6.1%} cumulative")
```

For a worked comparison of the two measures, see
[Concepts: Cumulative time vs self time](concepts.md#cumulative-time-vs-self-time).

### Custom aggregations

The same loop can group samples by function, thread, or state flag. This one
ranks functions by cumulative time:

```python
functions = Counter()
for sample in profile:
    functions.update({(frame.function, frame.file) for frame in sample})

print("Top functions (cumulative):")
for (function, file), count in functions.most_common(10):
    print(f"  {count / profile.sample_count:6.1%}  {function} ({file})")
```

To separate the threads, add `sample.thread_id` to the key. It is the OS
thread ID. The API does not expose thread names, but on Linux you can match the
ID with `threading.get_native_id()` in the target.

---

## How to understand whether your code is CPU-bound or I/O-bound

Your program is slow, but the cause can be computation, I/O, or lock waits.
CPU-bound code can need a better algorithm or a faster implementation.
I/O-bound code can need async operations, larger batches, or faster services.

Capture with the CLI's `--mode all`, which keeps every sample and records
whether the thread was on a CPU:

```bash
chronon run --mode all --format binary -d 10 -o profile_all.bin --pid 12345
```

Read that capture from Python and count the flags:

```python
import chronon

profile = chronon.read_profile("profile_all.bin")  # captured with --mode all
total = profile.sample_count
if total == 0:
    raise ValueError("The profile contains no samples")

on_cpu = sum(s.on_cpu for s in profile)
gil_held = sum(s.has_gil for s in profile)
in_gc = sum(s.in_gc for s in profile)

print(f"Total samples: {total}")
print(f"On CPU:        {on_cpu / total:.1%}")
print(f"Holding GIL:   {gil_held / total:.1%}")
print(f"In GC:         {in_gc / total:.1%}")
```

```
Total samples: 4004
On CPU:        52.8%
Holding GIL:   17.9%
In GC:         0.0%
```

In about half of the samples the thread was computing. In the rest it was
waiting, for its next rows or for the GIL.

!!! warning "CPU percentages require `--mode all`"

    The Python API has no equivalent of `--mode all`. Its default,
    `SamplingMode.All`, matches the CLI's `--mode wall` and leaves `on_cpu` as
    `False` in every sample. `SamplingMode.CpuOnly` keeps only on-CPU samples,
    so it cannot show the fraction of time off CPU.

The percentages are fractions of thread samples. They do not measure the
process's share of the machine's CPU capacity, and idle threads lower them. On
Linux, `on_cpu` also includes threads that are ready to run but wait for a CPU.
If Chronon cannot read a thread's state in this mode, it leaves `on_cpu` as
`False`, so failed reads reduce the estimate.

Use the result to choose the next step:

| Result | Meaning | Next step |
|--------|---------|-----------|
| High on CPU (over 80%) | Most samples are computation | Capture with `SamplingMode.CpuOnly` and inspect the hot lines |
| Low on CPU (under 20%) | Most samples are waits | Inspect the wall-clock stacks for I/O and locks |
| High GIL held, low on CPU | A thread can hold the GIL while it is off CPU | Inspect the stacks of the samples with `has_gil` set. See [GIL contention](#how-to-diagnose-gil-contention-in-multithreaded-code) |
| Noticeable GC | The interpreter was collecting garbage in those samples | Compare with a baseline and look for code that allocates many objects |

To see only the code that uses the CPU, capture with `SamplingMode.CpuOnly`:

```python
import chronon
from collections import Counter

job = chronon.profile_process(
    pid=12345,
    output_path="cpu_only.bin",
    duration_secs=10.0,
    mode=chronon.types.SamplingMode.CpuOnly,
)
job.wait(timeout=30.0)

cpu_profile = chronon.read_profile("cpu_only.bin")
self_counts = Counter(
    sample[0].line
    for sample in cpu_profile
    if len(sample) > 0 and "my_module.py" in sample[0].file
)

for line, count in self_counts.most_common(5):
    share = count / cpu_profile.sample_count
    print(f"  line {line}: {share:.1%} of on-CPU samples")
```

```
  line 13: 66.1% of on-CPU samples
  line 8: 11.3% of on-CPU samples
  line 12: 11.1% of on-CPU samples
  line 18: 9.3% of on-CPU samples
  line 23: 2.1% of on-CPU samples
```

The sleep on line 17 is gone from the list. I/O and lock waits drop out in the
same way, so what remains is the code that computes.

See [Profiling Modes](../guide/concepts.md#profiling-modes-and-thread-state) for
when to use each mode.

---

## How to diagnose GIL contention in multithreaded code

More threads did not improve your program's throughput, or they reduced it. You
suspect that the threads wait for the GIL.

<span id="collect-a-gil-focused-profile"></span>

### Analyze the contention picture

Start with a CLI `--mode all` capture, which records the CPU and GIL state of
every thread:

```bash
chronon run --mode all --format binary -d 10 -o profile_all.bin --pid 12345
```

Then count the flags:

```python
import chronon

profile = chronon.read_profile("profile_all.bin")  # captured with CLI --mode all
total = profile.sample_count or 1

has_gil = sum(s.has_gil for s in profile)
on_cpu_with_gil = sum(s.on_cpu and s.has_gil for s in profile)
gil_requested = sum(s.gil_requested for s in profile)

print(f"Total samples:            {total}")
print(f"Holding GIL:              {has_gil / total:.1%}")
print(f"On CPU while holding GIL: {on_cpu_with_gil / total:.1%}")
print(f"Waiting for GIL:          {gil_requested / total:.1%}")
```

For the example program on Python 3.15:

```
Total samples:            4004
Holding GIL:              18.7%
On CPU while holding GIL: 18.6%
Waiting for GIL:          21.2%
```

Only one thread can hold the GIL at a time, so with four threads "Holding GIL"
cannot go far above 25%. Here more samples wait for the GIL than hold it, so the
threads are competing for the lock.

<figure class="chr-fig">
<svg viewBox="0 0 420 168" role="img" aria-labelledby="thread-flags-title thread-flags-desc">
  <title id="thread-flags-title">The flags of one worker over time</title>
  <desc id="thread-flags-desc">One worker of the example program sleeps, waits for the GIL, parses, and compresses. has_gil is set only while it parses. gil_requested is set only while it waits. on_cpu is set while it parses and while it compresses.</desc>
  <text class="t-start" x="4" y="28.5">one worker</text>
  <path class="fig-line fig-line--faint" d="M156 8 V164"/>
  <path class="fig-line fig-line--faint" d="M254 8 V164"/>
  <path class="fig-line fig-line--faint" d="M316 8 V164"/>
  <rect class="fig-box" x="104" y="8" width="50" height="32" rx="4"/>
  <text x="129" y="28.5">sleep</text>
  <rect class="fig-box" x="158" y="8" width="94" height="32" rx="4"/>
  <text x="205" y="28.5">wait for GIL</text>
  <rect class="fig-box" x="256" y="8" width="58" height="32" rx="4"/>
  <text x="285" y="28.5">parse</text>
  <rect class="fig-box" x="318" y="8" width="98" height="32" rx="4"/>
  <text x="367" y="28.5">compress</text>
  <text class="t-mono t-start" x="4" y="77">has_gil</text>
  <rect class="fig-box fig-box--accent" x="256" y="60" width="58" height="26" rx="4"/>
  <text class="t-mono t-start" x="4" y="113">gil_requested</text>
  <rect class="fig-box fig-box--accent" x="158" y="96" width="94" height="26" rx="4"/>
  <text class="t-mono t-start" x="4" y="149">on_cpu</text>
  <rect class="fig-box fig-box--accent" x="256" y="132" width="160" height="26" rx="4"/>
</svg>
<figcaption>What one worker does, and the flags that a sample has at that moment. <code>compress</code> runs without the GIL.</figcaption>
</figure>

`gil_requested` needs a target that runs Python 3.15 or Chronon-patched 3.12. On
3.13 and 3.14 it is always `False`, so judge contention there by how close
"Holding GIL" comes to one thread's share. A free-threaded build has no GIL to
wait for, and `has_gil` marks every thread that is attached to the interpreter.

Use the counts to decide where to look:

- If many samples wait for the GIL, find the code that holds it, as shown in
  the next section.
- If threads hold the GIL while off CPU, inspect those stacks for code that
  blocks without releasing it.
- If few samples hold the GIL, check individual threads before you rule out
  contention. Idle threads lower the total percentage.

### Find which lines hold the GIL the longest

`SamplingMode.GilOnly` keeps a sample only when its thread holds the GIL. It
excludes threads that sleep, wait for I/O, or run C code without the GIL:

```python
import chronon
from collections import Counter

job = chronon.profile_process(
    pid=12345,
    output_path="gil.bin",
    duration_secs=10.0,
    mode=chronon.types.SamplingMode.GilOnly,
)
job.wait(timeout=30.0)

gil_profile = chronon.read_profile("gil.bin")
holders = Counter(
    (sample[0].file, sample[0].line) for sample in gil_profile if len(sample) > 0
)

print("Hottest lines under GIL (self time):")
for (file, line), count in holders.most_common(5):
    print(f"  {count / gil_profile.sample_count:6.1%}  {file}:{line}")
```

```
Hottest lines under GIL (self time):
   35.1%  /path/to/my_module.py:8
   34.9%  /path/to/my_module.py:12
   23.7%  /path/to/my_module.py:18
    5.2%  /path/to/my_module.py:23
    0.8%  /path/to/my_module.py:13
```

Lines 8, 12, and 18 convert numbers and text in pure Python, and they are what
the other threads wait for. Line 13 is the most expensive line of the program,
but it barely appears here, because `zlib` releases the GIL while it compresses.

Optimize the lines at the top, or move their work somewhere that does not need
this GIL: a C extension that releases it, or separate processes with
`concurrent.futures.ProcessPoolExecutor`.

---

## How to profile code that uses C extensions

When time disappears into NumPy, OpenSSL, lxml, or another C extension,
a Python-only profile stops at the line that called it. You see that your code
called `np.dot()`, but not what happens inside. Capture with `native=True` to
see the C functions underneath:

```python
import chronon

job = chronon.profile_process(
    pid=12345,
    output_path="native.bin",
    duration_secs=10.0,
    native=True,
)
result = job.wait(timeout=30.0)
```

Chronon combines the Python and native stacks into one, so you can follow a
call from Python through the interpreter and the extension to an individual C
function.

### Reading the results

Print the first stack that is inside zlib's `deflate` code:

```python
profile = chronon.read_profile("native.bin")
for sample in profile:
    if not any("deflate" in frame.function for frame in sample):
        continue
    for frame in sample:
        native_tag = " [native]" if frame.is_native else ""
        print(f"  {frame.function} @ {frame.file}:{frame.line}{native_tag}")
    break  # just show the first match
```

```
  deflate_slow @ python3.14:-1 [native]
  deflate @ python3.14:-1 [native]
  zlib_compress_impl @ python3.14:-1 [native]
  zlib_compress @ python3.14:-1 [native]
  PyObject_Vectorcall @ python3.14:-1 [native]
  TAIL_CALL_CALL_KW_NON_PY.llvm.641356221097560969 @ python3.14:-1 [native]
  process_batch @ /path/to/my_module.py:13
  worker @ /path/to/my_module.py:23
  ...
```

Line 13 spends its time in `deflate_slow`, the function that `zlib` uses at high
compression levels. A lower level would make it faster.

`frame.is_native` separates the two kinds of frame. For a native frame, `file`
is usually the name of the library or executable, and `line` is `-1` when no
source line is known. Python frames point to `.py` files.
This stack also contains frames of the Python runtime, such as
`PyObject_Vectorcall`. The CLI hides them unless you pass
`--show-python-runtime`.

### When to use native profiling

Use native capture when:

- a line that only calls an extension has high self time, and you want to know
  which C function is responsible
- you wrote the C extension and want to find its hot functions
- you want to see the cost of the interpreter itself, such as object allocation
  or attribute lookup, next to your Python code

!!! warning

    Native capture suspends the target's threads for each sample and does more
    work per sample, so it adds overhead and collects fewer samples than
    Python-only capture. Function names come from the symbols of the target's
    libraries. Without symbols, a function gets a name made from
    its offset, such as `fun_1120`.

    See [Native Profiling](../guide/concepts.md#native-stack-unwinding) for
    platform requirements and symbol resolution.

---

## How to capture and analyze per-opcode hotspot data

A profile tells you that a line is hot, but the line contains several
operations, as in `result = a.process(x) + b.transform(y)`. Opcode capture
records which bytecode instruction each frame was executing, and where in the
line it is.

### Collecting opcode data

```python
import chronon

job = chronon.profile_process(
    pid=12345,
    output_path="opcodes.bin",
    duration_secs=10.0,
    opcodes=True,
)
result = job.wait(timeout=30.0)
```

This adds a small amount of overhead per sample and makes the file larger.

### Analyzing opcode data

Count the instructions of the leaf frames, together with their line and column
range:

```python
import opcode
from collections import Counter

profile = chronon.read_profile("opcodes.bin")
if not profile.has_opcodes():
    raise ValueError("Capture the profile with opcodes=True")

hot = Counter()
for sample in profile:
    if len(sample) == 0:
        continue
    leaf = sample[0]
    if leaf.opcode is not None and "my_module.py" in leaf.file:
        hot[leaf.line, leaf.column, leaf.end_column, leaf.opcode] += 1

for (line, start, end, op), count in hot.most_common(5):
    print(f"  {count / profile.sample_count:6.1%}  line {line}, "
          f"columns {start}-{end}  {opcode.opname[op]}")
```

```
   48.2%  line 13, columns 11-48  CALL_KW_NON_PY
   33.7%  line 17, columns 4-21  CALL_BUILTIN_O
    3.4%  line 18, columns 12-18  CALL_STR_1
    3.3%  line 12, columns 20-30  CALL_STR_1
    2.5%  line 8, columns 12-20  CALL_BUILTIN_CLASS
```

`column` and `end_column` are byte offsets in the UTF-8 source, counted from 0,
as in CPython's code objects. Together they mark the expression that was
running: on line 12, columns 20 to 30 are the `str(value)` call.

Opcode numbers change between Python versions. Run the analysis with the same
version as the target (`profile.python_version`), or the names will be wrong. On
Python 3.13, specialized instructions appear as numbers, because `opcode.opname`
lists them only from 3.14.

---

## How to compare two profiles for regression detection

You want to know which code became faster or slower after a code, dependency, or
configuration change. Capture the program before and after with the same options,
then compare percentages:

```python
import chronon
from collections import Counter


def self_percentages(profile, source_file):
    """Percentage of all samples in which each line was the leaf."""
    counts = Counter(
        sample[0].line
        for sample in profile
        if len(sample) > 0 and source_file in sample[0].file
    )
    total = profile.sample_count or 1
    return {line: count / total * 100 for line, count in counts.items()}


before = self_percentages(chronon.read_profile("before.bin"), "my_module.py")
after = self_percentages(chronon.read_profile("after.bin"), "my_module.py")

changes = []
for line in before.keys() | after.keys():
    delta = after.get(line, 0.0) - before.get(line, 0.0)
    if abs(delta) > 0.5:  # percentage points
        changes.append((line, delta))
changes.sort(key=lambda change: abs(change[1]), reverse=True)

print("Lines with the largest change in self time:")
for line, delta in changes[:10]:
    print(f"  line {line:4d}: {before.get(line, 0.0):5.1f}% -> "
          f"{after.get(line, 0.0):5.1f}%  ({delta:+.1f} points)")
```

For this output, the "after" program uses `level=1` instead of `level=9` on
line 13, and both captures use `SamplingMode.CpuOnly`:

```
Lines with the largest change in self time:
  line   13:  65.7% ->  19.5%  (-46.2 points)
  line   12:  11.8% ->  28.6%  (+16.9 points)
  line    8:  12.0% ->  28.0%  (+16.0 points)
  line   18:   8.5% ->  18.8%  (+10.2 points)
  line   23:   1.8% ->   4.4%  (+2.6 points)
  line   17:   0.2% ->   0.7%  (+0.6 points)
```

Percentages make captures of different lengths comparable. A function that took
200 ms in a 2-second profile and 400 ms in a 4-second profile is not a
regression: it is 10% of the total in both.

Percentages are also relative to each other: a line can gain share without
getting slower, as lines 8, 12, and 18 did here. Look first for the change that
you can explain, and confirm a suspected regression with a timing benchmark. The
comparison matches line numbers, so if the edit moved code, key the counts by
`frame.function` instead.

<figure class="chr-fig">
<svg viewBox="0 0 420 166" role="img" aria-labelledby="line-shares-title line-shares-desc">
  <title id="line-shares-title">The other lines keep their length and gain share</title>
  <desc id="line-shares-desc">CPU time per batch, before and after the change. Before, line 13 has 65.7% and the other lines 34.3%. After, line 13 is much shorter and has 19.5%. The other lines are as long as before, but now have 80.5%.</desc>
  <text class="t-title t-start" x="4" y="16">BEFORE</text>
  <rect class="fig-panel fig-panel--strong" x="4" y="26" width="141.2" height="44" rx="3"/>
  <rect class="fig-box fig-box--accent" x="145.2" y="26" width="270.8" height="44" rx="3"/>
  <text x="74.6" y="45">other lines</text>
  <text x="74.6" y="62">34.3%</text>
  <text x="280.6" y="45">line 13</text>
  <text x="280.6" y="62">65.7%</text>
  <text class="t-title t-start" x="4" y="106">AFTER</text>
  <rect class="fig-panel fig-panel--strong" x="4" y="116" width="142.6" height="44" rx="3"/>
  <rect class="fig-box fig-box--accent" x="146.6" y="116" width="34.5" height="44" rx="3"/>
  <text x="75.3" y="135">other lines</text>
  <text x="75.3" y="152">80.5%</text>
  <text class="t-start" x="191" y="135">line 13</text>
  <text class="t-start" x="191" y="152">19.5%</text>
</svg>
<figcaption>Only line 13 got shorter. The other lines take as long as before, but their share grows.</figcaption>
</figure>

To compare CPU use, GIL use, or garbage collection as well, capture both runs
with the CLI's `--mode all` and count the flags as in
[CPU-bound or I/O-bound](#how-to-understand-whether-your-code-is-cpu-bound-or-io-bound).

---

## How to iterate over individual samples and frames

You want to build your own analysis: a timeline, a filter, or a comparison of
stacks and state flags. A `Profile` yields `Sample` objects ordered by
timestamp, and each `Sample` yields its `Frame` objects.

### Walking samples

```python
import chronon
from itertools import islice

profile = chronon.read_profile("profile.bin")

for sample in islice(profile, 2):
    # Each sample is a snapshot of one thread at one point in time
    print(f"Thread {sample.thread_id} at t={sample.timestamp_us}us")
    print(f"  GIL: {sample.has_gil}  GC: {sample.in_gc}  depth: {len(sample)}")
    # Frames are innermost (leaf) first
    for frame in sample:
        print(f"    {frame.function} @ {frame.file}:{frame.line}")
```

```
Thread 2460952 at t=1798249878793611us
  GIL: False  GC: False  depth: 5
    fetch_rows @ /path/to/my_module.py:17
    worker @ /path/to/my_module.py:23
    Thread.run @ /path/to/lib/python3.14/threading.py:1024
    Thread._bootstrap_inner @ /path/to/lib/python3.14/threading.py:1082
    Thread._bootstrap @ /path/to/lib/python3.14/threading.py:1044
Thread 2460951 at t=1798249878793611us
  GIL: True  GC: False  depth: 4
    worker @ /path/to/my_module.py:23
    ...
```

Each `Sample` has:

- **State flags**: `has_gil`, `on_cpu`, `cpu_unknown`, `gil_requested`,
  `has_exception`, `in_gc`.
- **Metadata**: `thread_id`, `process_id`, `timestamp_us`.
- **Stack**: iterable over `Frame` objects, innermost first.
  Also supports `len(sample)` and indexing `sample[0]`.

In a file captured with `chronon run`, the frames come in the opposite order, so
the leaf is `sample[-1]`. See
[Frames and their ordering](concepts.md#frames-and-their-ordering).

### Filtering samples by state

`has_gil` and `in_gc` are set in every mode. The other flags depend on the mode and
the target's Python version, and a flag that was not collected is `False`. The
[status flags table](concepts.md#status-flags) lists what each one needs.

```python
import chronon

profile = chronon.read_profile("profile_all.bin")  # captured with CLI --mode all

# Threads that computed without holding the GIL, such as inside zlib
native_work = [s for s in profile if s.on_cpu and not s.has_gil]
print(f"{len(native_work)} of {profile.sample_count} samples "
      f"on CPU without the GIL")

# Samples from a specific thread
first_tid = next(iter(profile)).thread_id
thread_samples = [s for s in profile if s.thread_id == first_tid]
print(f"{len(thread_samples)} samples from thread {first_tid}")
```

### Building a timeline

Because samples have timestamps, you can see how a thread moved from one
function to the next. This code merges consecutive samples with the same leaf
function:

```python
import chronon
from itertools import groupby

profile = chronon.read_profile("profile.bin")
first_tid = next(iter(profile)).thread_id
thread_samples = [s for s in profile if s.thread_id == first_tid]

start_us = thread_samples[0].timestamp_us
for function, group in groupby(
    thread_samples[:40], key=lambda s: s[0].function if len(s) else "(idle)"
):
    group = list(group)
    offset_ms = (group[0].timestamp_us - start_us) / 1000
    print(f"  {offset_ms:7.1f}ms  {function}  ({len(group)} samples)")
```

With a capture at `sample_interval_us=100`, these 40 samples cover about 7
milliseconds, here most of one batch:

```
      0.0ms  fetch_rows  (18 samples)
      3.0ms  parse  (6 samples)
      4.0ms  process_batch.<locals>.<genexpr>  (4 samples)
      4.7ms  process_batch  (12 samples)
```

The thread fetches its rows, parses them, builds the text, and compresses it.

---

## How to export profile data for external tools

You have a profile and want to look at it as a flamegraph, or open it in a
viewer. The way to do it depends on what captured the file.

### Exporting collapsed stacks

If you captured the file with the Python API, write collapsed stacks: one line
per unique stack, with the frames separated by semicolons and followed by a
sample count. Many viewers read this format.

```python
import chronon
from collections import Counter

profile = chronon.read_profile("profile.bin")

stacks = Counter()
for sample in profile:
    if len(sample) == 0:
        continue
    # Collapsed stacks list the outermost caller first
    stack = ";".join(
        f"{frame.function} ({frame.file}:{frame.line})"
        for frame in reversed(list(sample))
    )
    stacks[stack] += 1

with open("profile.folded", "w") as f:
    for stack, count in stacks.items():
        f.write(f"{stack} {count}\n")
```

Drag the file into [Speedscope](https://www.speedscope.app/), or render it as an
SVG with [flamegraph.pl](https://github.com/brendangregg/FlameGraph):

```bash
flamegraph.pl profile.folded > profile.svg
```

### Custom analysis on collapsed stacks

The `stacks` counter from the previous step also answers questions about whole
stacks:

```python
total_samples = stacks.total()

top_stack, top_count = stacks.most_common(1)[0]
print(f"Most common of {len(stacks)} stacks ({top_count / total_samples:.1%}):")
for frame in top_stack.split(";"):
    print(f"  {frame}")

target_func = "process_batch"
matching = sum(count for stack, count in stacks.items() if target_func in stack)
print(f"Stacks containing {target_func!r}: {matching / total_samples:.1%}")
```

### Other export formats

If you can capture with the CLI, `chronon replay` converts the file to any of its
output formats:

```bash
chronon run --format binary -d 10 -o cli.bin --pid 12345
chronon replay cli.bin -o cli.svg
chronon replay --format speedscope cli.bin -o cli.speedscope.json
chronon replay --format gecko cli.bin -o cli.gecko.json
```

Open the SVG flamegraph in a browser, the Speedscope file at
[speedscope.app](https://www.speedscope.app/), and the Gecko file at
[profiler.firefox.com](https://profiler.firefox.com/). See
[Output Formats](../guide/concepts.md#output-formats) for the other formats and
their trade-offs.

!!! warning "Do not replay a file from the Python API"

    `profile_process()` and `chronon run` store the frames of a stack in opposite
    orders, and `chronon replay` expects the CLI's order. It draws a Python API
    capture upside down, with the leaf functions as the callers. See
    [Frames and their ordering](concepts.md#frames-and-their-ordering).

---

## How to render terminal heatmaps (non-Jupyter)

You want to see hot lines next to the source code without opening a notebook or
a browser. Print the result of `render_text_heatmap()`:

```python
import chronon
from pathlib import Path
from chronon.visualization import render_text_heatmap

source = Path("my_module.py").read_text(encoding="utf-8")
profile = chronon.read_profile("cpu_only.bin")
print(render_text_heatmap(source, profile, "my_module.py", use_self=True))
```

```
Mode: Self | Samples: 19482 | Total: 19.48s
...
  11                  def process_batch(rows):
  12  11.1%    2.17s      text = ",".join(str(value) for value in parse(rows))
  13  66.1%   12.87s      return zlib.compress(text.encode(), level=9)
  14
  15
  16                  def fetch_rows():
  17   0.1%   23.0ms      time.sleep(0.005)  # stands in for a network call
  18   9.3%    1.81s      return [str(n) for n in range(20_000)]
```

In a terminal, lines above 5% are bold, lines above 10% have a yellow
background, and lines above 30% have a red one. The percentages are shares of
the time in this file. The times use the requested sample interval, so treat
them as a lower bound.

Pass `use_self=False`, the default, to see cumulative time instead. One sample
then counts for every line on its stack, so the total exceeds the sampled time.
The percentages are shares of that total: use them to compare lines with each
other.

The third argument selects the frames to count. Files with the same base name
match too, so a relative path works. Self times need a file captured with the
Python API, because a CLI capture stores its
[frames in the opposite order](concepts.md#frames-and-their-ordering).

For an interactive version, use the [`%%profile` magic](jupyter.md) in a notebook,
or write an HTML file with
[`render_heatmap_html()`](jupyter.md#programmatic-rendering-helpers).

---

## How to take snapshots during profiling

You want to look at a long capture before it ends, or compare its phases, such
as the early and late iterations of a training loop. A snapshot saves
everything collected so far to a separate file while the capture continues.

### Taking snapshots

Call `snapshot()` on the job:

```python
import chronon
import time

job = chronon.profile_process(
    pid=12345,
    output_path="profile.bin",
    duration_secs=60.0,
)

time.sleep(10.0)
snap1 = job.snapshot()  # profile.001.bin

time.sleep(10.0)
snap2 = job.snapshot()  # profile.002.bin

# Each snapshot is a valid, loadable profile
p1 = chronon.read_profile(snap1)
p2 = chronon.read_profile(snap2)
print(f"After 10s: {p1.sample_count} samples")
print(f"After 20s: {p2.sample_count} samples")
```

`snapshot()` returns the path once the file is written. The sampling thread
writes it between two samples, so a large snapshot can delay the next one.

### Auto-generated vs explicit filenames

Without an argument, `snapshot()` numbers the files after the job's output
path: `profile.bin` gives `profile.001.bin`, then `profile.002.bin`. To choose
the name yourself, pass a path while the job is running:

```python
snap = job.snapshot("checkpoint_epoch3.bin")
```

### Comparing snapshots

Each snapshot contains all the data since the start of the capture. To see what
happened between two of them, subtract the earlier counts:

<figure class="chr-fig">
<svg viewBox="0 0 420 170" role="img" aria-labelledby="two-snapshots-title two-snapshots-desc">
  <title id="two-snapshots-title">The second snapshot contains the first</title>
  <desc id="two-snapshots-desc">The snapshot p1 covers the first 10 seconds. The snapshot p2 covers all 20 seconds. p2 minus p1 leaves the next 10 seconds.</desc>
  <text class="t-sm" x="130" y="16">0 s</text>
  <text class="t-sm" x="273" y="16">10 s</text>
  <text class="t-sm t-end" x="416" y="16">20 s</text>
  <text class="t-mono t-start" x="4" y="52.5">p1</text>
  <rect class="fig-panel fig-panel--strong" x="130" y="30" width="143" height="36" rx="3"/>
  <text x="201.5" y="52.5">first 10 seconds</text>
  <text class="t-mono t-start" x="4" y="100.5">p2</text>
  <rect class="fig-panel fig-panel--strong" x="130" y="78" width="286" height="36" rx="3"/>
  <text class="t-start" x="4" y="148.5">difference</text>
  <rect class="fig-box fig-box--accent" x="273" y="126" width="143" height="36" rx="3"/>
  <text x="344.5" y="148.5">next 10 seconds</text>
  <text x="201.5" y="100.5">first 10 seconds</text>
  <text x="344.5" y="100.5">next 10 seconds</text>
  <path class="fig-line fig-line--dash" d="M273 24 V166"/>
</svg>
<figcaption>Both snapshots start at the beginning. The difference is what happened between them.</figcaption>
</figure>

```python
from collections import Counter


def leaf_functions(profile):
    return Counter(sample[0].function for sample in profile if len(sample) > 0)


early = leaf_functions(p1)
late = leaf_functions(p2) - early

for title, counts in [("First 10 seconds", early), ("Next 10 seconds", late)]:
    print(title)
    for function, count in counts.most_common(5):
        print(f"  {function}: {count / counts.total():.1%}")

result = job.wait(timeout=120.0)  # or job.cancel() first, to stop now
```

!!! warning

    `snapshot()` raises `RuntimeError` after the job completes. You can check
    `job.done` first, but the job can still complete between that check and the
    call, so handle the exception too.

The CLI provides the same capability through the `--control` channel's
`snapshot` command. See
[How-To: Use the control channel](../guide/how-to.md#how-to-use-the-control-channel-for-runtime-commands).

---

## How to stream live data without saving to disk

You want to react to what a process is doing now, for example in a dashboard or
a watchdog, and you do not need a file.

### Basic streaming

`stream_process()` returns an iterator of `SampleRecord` objects, one per tick:

```python
import chronon

with chronon.stream_process(
    pid=12345,
    sample_interval_us=500_000,  # two ticks per second
    duration_secs=10.0,
) as records:
    for record in records:
        for thread in record.threads:
            top = thread.frames[0].function if thread.frames else "(idle)"
            gil = "GIL" if thread.has_gil else "---"
            print(f"  t={record.timestamp_us}  thread={thread.id}  "
                  f"{gil}  {top}")
```

```
  t=1798249855740499  thread=2460952  ---  process_batch
  t=1798249855740499  thread=2460951  GIL  parse
  t=1798249855740499  thread=2460950  ---  fetch_rows
  t=1798249855740499  thread=2460949  ---  process_batch
  ...
```

Each `SampleRecord` has:

- **`timestamp_us`**: Microseconds since the Unix epoch.
- **`threads`**: A list of `ThreadSnapshot` objects, one per captured
  thread, each with a thread ID, an interpreter ID, status flags, and a
  `frames` list. See the
  [reference](reference.md#chronon.types.ThreadSnapshot) for all the fields.

The loop ends when the duration expires or the target exits. Chronon attaches
in the background, so a wrong PID or missing permission raises `RuntimeError`
or `PermissionError` from the loop. Leaving the `with` block stops the capture,
also when your own code raises. If the loop runs in a background thread, tell that
thread to leave the loop, for example with a `threading.Event` that it checks for
each record: `close()` raises `RuntimeError` while another thread waits for a record.

The stream holds up to 128 records that you have not read yet. When it is
full, sampling waits for you, so a loop that is slower than the sample interval
falls behind and then lowers the rate. A loop that takes 10 ms per record reads
records that are 1.3 seconds old.

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 420 100" role="img" aria-labelledby="slow-loop-title slow-loop-desc">
  <title id="slow-loop-title">A slow loop reads old records</title>
  <desc id="slow-loop-desc">Chronon puts records into a buffer that is full with 128 records, and your loop takes them out at the other end. A new record passes through the whole buffer, and is 1.3 seconds old when the loop reads it.</desc>
  <defs>
    <pattern id="slow-loop-row" patternUnits="userSpaceOnUse" x="110" y="0" width="25" height="80"><rect class="fig-dot fig-dot--quiet" x="3.5" y="31" width="18" height="18" rx="3"/></pattern>
    <clipPath id="slow-loop-clip"><rect x="110" y="20" width="200" height="40"/></clipPath>
  </defs>
  <rect class="fig-box" x="6" y="2" width="83" height="68" rx="5"/>
  <text x="47.5" y="21">Chronon</text>
  <rect class="fig-box" x="331" y="2" width="83" height="68" rx="5"/>
  <text x="372.5" y="21">your loop</text>
  <rect class="fig-panel fig-panel--strong" x="110" y="20" width="200" height="40" rx="5"/>
  <path class="fig-line" d="M89 40 H108.5" marker-end="url(#arrow)"/>
  <path class="fig-line" d="M310 40 H329.5" marker-end="url(#arrow)"/>
  <g clip-path="url(#slow-loop-clip)">
    <rect class="fig-drift" x="-215" y="20" width="525" height="40" fill="url(#slow-loop-row)" style="--x:325px"/>
  </g>
  <g class="fig-in-1"><rect class="fig-dot fig-drift" x="38.5" y="31" width="18" height="18" rx="3" style="--x:325px"/></g>
  <text class="t-sm" x="210" y="92">128 records</text>
  <text class="t-accent fig-in-4" x="372.5" y="92" style="--at:.6">1.3 s old</text>
</svg>
<figcaption>When the loop is slow, the buffer is full, and every record waits behind 128 others.</figcaption>
</figure>

### Building a watchdog

Use repeated samples to find threads that remain in the same function:

```python
import chronon
import time

STUCK_AFTER_SECS = 5
last_seen: dict[int, tuple[str, float]] = {}  # thread ID: (function, since)

with chronon.stream_process(pid=12345, sample_interval_us=1_000_000) as records:
    for record in records:
        now = time.monotonic()
        for thread in record.threads:
            top = thread.frames[0].function if thread.frames else "(idle)"
            function, since = last_seen.get(thread.id, (None, now))
            if function != top:
                last_seen[thread.id] = (top, now)
            elif now - since > STUCK_AFTER_SECS:
                print(f"WARNING: thread {thread.id} in {top} "
                      f"for {now - since:.0f}s")
```

For a thread that sleeps in a function called `waiting`, it prints one warning
per second:

```
WARNING: thread 2876781 in waiting for 5s
WARNING: thread 2876781 in waiting for 6s
```

The example program moves between functions too quickly to trigger it. The stream
has no `duration_secs`, so it runs until the target exits or you stop the script.

The watchdog cannot tell one long call from many short calls to the same
function. Before you act on a warning, look at the full stack in
`thread.frames`.

### Single-shot sampling with `Profiler`

To decide yourself when each sample is taken, use the `Profiler` class:

```python
import chronon
import time

profiler = chronon.types.Profiler(pid=12345)

for _ in range(10):
    for thread in profiler.sample():
        top = thread.frames[0].function if thread.frames else "(idle)"
        gil = "GIL" if thread.has_gil else "---"
        print(f"  thread {thread.id}  {gil}  {top}")
    print()
    time.sleep(1.0)
```

`Profiler` attaches when you create it and stays attached, so the samples
themselves do not pay for it. Use it from the thread that created it. `sample()`
raises `RuntimeError` if it cannot read a consistent stack or the target has
exited; the recorded and streaming captures skip such failures for you.

!!! tip

    You can query the target's Python version without a full sample:

    ```python
    major, minor, micro = profiler.python_version()
    print(f"Target is Python {major}.{minor}.{micro}")
    ```

See the [Reference](reference.md#chronon.types.Profiler) for the full
`Profiler` API.

---

## How to reduce failed samples with blocking mode

Some samples in your capture fail, and you want to know whether that matters and
how to avoid it.

### Why samples fail

By default, Chronon reads the target's memory while the target runs. If a
thread changes its stack in the middle of a read, Chronon detects the
inconsistency, tries again, and discards the sample if every retry fails. For
most programs these losses are too few to matter. They become more frequent
when:

- the stack is hundreds of frames deep, because each sample takes longer to read
- the program switches frames very often, as asyncio does with many small tasks

To check whether your program is affected, capture it once with the CLI. The
`--show-stats` option counts the failures:

```bash
chronon run --show-stats --format binary -d 5 -o check.bin --pid 12345
```

Look at the "Failed Sample Statistics" at the end of the output. If only a few
percent of the samples failed, stay with the default, unless your program spends its
time in generators or async code.

The statistics do not count all errors in such programs. On Python 3.13 and
3.14, generators can appear without their callers. On Python 3.15, the time of a
generator can go to the function that consumes it. Use blocking mode there even
when few samples failed.

### Using blocking mode

Blocking mode suspends the target's threads while Chronon reads their stacks,
so a stack cannot change during the read:

```python
import chronon

job = chronon.profile_process(
    pid=12345,
    output_path="profile.bin",
    duration_secs=10.0,
    blocking=True,
)
result = job.wait(timeout=30.0)

profile = chronon.read_profile("profile.bin")
ticks = len({sample.timestamp_us for sample in profile})
print(f"{ticks} ticks, {result.sample_count} samples")
```

```
7458 ticks, 29832 samples
```

Compare the ticks with a default capture. Stopping the threads takes time, so a
blocking capture usually records fewer ticks than a default one at the same
interval. If it falls far behind the interval you asked for, raise
`sample_interval_us`.

!!! warning

    Every sample pauses the target. The total pause grows with the sample rate
    and the number of threads, and it can disturb timing-sensitive code. To
    measure it, add `--blocking` to the CLI command above and read "Target
    stopped % of runtime".

    See [Blocking vs Non-blocking](../internals/blocking-mode.md) for how blocking mode works.

---

## How to profile subinterpreters

Your target creates several Python interpreters in one process. The capture
functions sample only the main interpreter unless you pass
`subinterpreters=True`.

To try it, save the
[subinterpreter example](../guide/how-to.md#how-to-profile-subinterpreters) as
`subinterpreter_demo.py`. Then run this script from the same directory with
Python 3.14 or newer, which the example needs. It starts the example, saves a
two-second capture, and takes one live sample:

```python
import subprocess
import sys

import chronon

proc = subprocess.Popen(
    [sys.executable, "subinterpreter_demo.py"],
    stdout=subprocess.PIPE,
    text=True,
)
try:
    assert proc.stdout is not None
    if proc.stdout.readline().strip() != "Ready":
        raise RuntimeError("Target did not become ready")

    job = chronon.profile_process(
        proc.pid,
        "interpreters.bin",
        duration_secs=2.0,
        subinterpreters=True,
    )
    result = job.wait(timeout=10.0)
    print(f"Collected {result.sample_count} samples")

    profiler = chronon.types.Profiler(
        proc.pid, subinterpreters=True, blocking=True
    )
    for thread in profiler.sample():
        print(f"Thread {thread.id}, interpreter {thread.interpreter_id}")
        for frame in thread.frames:
            print(f"  {frame.function}")
finally:
    proc.wait(timeout=15.0)
    if proc.stdout is not None:
        proc.stdout.close()
```

The live sample shows the main thread inside `calculate`, which runs in a
second interpreter:

```
Thread 2225198, interpreter 1
  calculate.<locals>.<genexpr>
  calculate
  <interpreter 1>
  Interpreter._call
  Interpreter.call
  <module>
  <interpreter 0>
```

When one interpreter calls another on the same OS thread, Chronon combines
their frames into one stack, which counts as one sample. The synthetic
`<interpreter N>` frames mark the boundaries, and the saved profile keeps them
too. `ThreadSnapshot.interpreter_id` identifies the interpreter that owns the
innermost Python frames. The IDs can differ in your application.

The live sample uses [blocking mode](#how-to-reduce-failed-samples-with-blocking-mode).

`profile_self()`, `stream_process()`, and `stream_self()` accept the same option.
In Jupyter, use `%%profile --subinterpreters`.

---

## How to check whether a process can be profiled

A process manager, container orchestrator, or monitoring system gives your
script PIDs, and not all of them belong to Python. Check each one before you
attach:

```python
import chronon

pid = 12345
if chronon.is_python_process(pid):
    job = chronon.profile_process(pid, "profile.bin", duration_secs=10.0)
    result = job.wait(timeout=30.0)
    print(f"Profiled {result.sample_count} samples")
else:
    print(f"PID {pid} is not a supported Python process")
```

`is_python_process()` returns `True` if it finds a running interpreter of a
[supported version](../guide/concepts.md#python-version-compatibility): Python
3.13 or newer, or a Chronon-patched 3.12. It returns `False` for older versions
and unpatched 3.12, which lack the debug offsets that Chronon depends on, and
for a PID that does not exist.

If the operating system does not let you inspect the process, it raises
`PermissionError`. The check only reads a small amount of memory. It does not
suspend threads or collect samples.

### Scanning for profilable processes

This script lists every process on the machine that you can profile. It uses
the third-party `psutil` package:

```python
import chronon
import psutil

python_pids = []
for p in psutil.process_iter(["pid", "name"]):
    try:
        if chronon.is_python_process(p.pid):
            python_pids.append((p.pid, p.name()))
    except (PermissionError, psutil.NoSuchProcess, psutil.AccessDenied):
        continue

print(f"Found {len(python_pids)} profilable Python processes:")
for pid, name in python_pids:
    print(f"  PID {pid}: {name}")
```

---

## How to integrate profiling into a CI pipeline

You want your CI to fail when a change makes a known hot line more expensive.

### Basic CI profiling script

This script runs a benchmark, profiles it, and compares the share of selected
lines with a limit. Set `BENCHMARK` and `LIMITS` for your project:

```python
#!/usr/bin/env python3
"""Profile a benchmark and check for regressions."""
import subprocess
import sys
import time
from collections import Counter

import chronon

BENCHMARK = "benchmarks/main_benchmark.py"
LIMITS = {
    42: 30.0,  # line 42 may use at most 30% of the on-CPU samples
    67: 10.0,  # line 67 may use at most 10%
}

# 1. Launch the benchmark and wait for its interpreter
proc = subprocess.Popen([sys.executable, BENCHMARK])
for _ in range(50):
    if chronon.is_python_process(proc.pid):
        break
    time.sleep(0.1)
else:
    proc.kill()
    sys.exit("ERROR: benchmark did not start a Python process")

# 2. Profile it for up to 30 seconds
job = chronon.profile_process(
    pid=proc.pid,
    output_path="ci_profile.bin",
    duration_secs=30.0,
    mode=chronon.types.SamplingMode.CpuOnly,
)
result = job.wait(timeout=60.0)
if proc.wait() != 0:
    sys.exit("ERROR: benchmark failed")
if result.sample_count == 0:
    sys.exit("ERROR: collected zero samples")

# 3. Compute the self-time share of each line
profile = chronon.read_profile("ci_profile.bin")
counts = Counter(
    sample[0].line
    for sample in profile
    if len(sample) > 0 and BENCHMARK in sample[0].file
)

# 4. Compare with the limits
failures = []
for line, limit in LIMITS.items():
    share = counts[line] / profile.sample_count * 100
    if share > limit:
        failures.append(f"line {line}: {share:.1f}% (limit: {limit}%)")

if failures:
    print("PERFORMANCE REGRESSION DETECTED:")
    for failure in failures:
        print(f"  {failure}")
    sys.exit(1)
print(f"All checks passed ({result.sample_count} samples, "
      f"{result.duration_secs:.1f}s)")
```

### What to check

- A limit per line, as in the script, catches a known hot path that grows. Leave
  a margin, because sampled percentages vary from run to run.
- A comparison with a saved profile of the last good commit also finds
  regressions in lines that you did not list. See
  [How to compare two profiles](#how-to-compare-two-profiles-for-regression-detection).
- A minimum sample count protects both checks. With few samples, the
  percentages are mostly noise.
- CPU utilization needs a CLI `--mode all` capture. The script's `CpuOnly`
  profile contains no off-CPU samples to compare with.

!!! tip

    Save the binary profile as a CI artifact. If a check fails, download it and
    analyze it locally with `read_profile()`.

## See also

- [API Reference](reference.md): every signature, default, and exception
- [Concepts](concepts.md): what samples and frames contain
- [Command-line how-to guides](../guide/how-to.md): permissions, containers, and
  other tasks that need no Python code
