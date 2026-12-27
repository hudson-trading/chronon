---
title: "Python API Concepts"
description: "How the Python API is organized, what samples and frames contain, and how self time differs from cumulative time."
---

# Python API Concepts

This page explains how the Python API is organized, what a sample contains, and
how to read the numbers in a profile. It then covers the choices you make for
each capture: the sampling mode, native frames, and opcodes.

For a guided introduction, see the [Tutorial](tutorial.md).
For signatures and types, see the [API Reference](reference.md).

---

## The three-layer API

Chronon offers three ways to collect data from Python. They share one capture
engine, which attaches to the target, reads its memory, and walks its stacks.
They differ in who controls the sampling loop and where the data goes:

<figure class="chr-fig">
<svg viewBox="0 0 420 240" role="img" aria-labelledby="sampling-loop-title sampling-loop-desc">
  <title id="sampling-loop-title">Who runs the sampling loop</title>
  <desc id="sampling-loop-desc">Three rows. Batch: Chronon runs the loop, and its samples go into profile.bin. Streaming: Chronon runs the loop, and its samples go to your code. Live: your code runs the loop. It calls sample(), and one result comes back.</desc>
  <text class="t-title t-start" x="4" y="14">BATCH</text>
  <rect class="fig-box" x="4" y="24" width="130" height="44" rx="4"/>
  <rect class="fig-box" x="286" y="24" width="130" height="44" rx="4"/>
  <path class="fig-line fig-line--accent" d="M37.53 40.5 A11 11 0 1 1 28 35 H35.2" marker-end="url(#arrow-accent)"/>
  <text class="t-start" x="50" y="50.5">Chronon</text>
  <path class="fig-line" d="M134 46 H284.5" marker-end="url(#arrow)"/>
  <circle class="fig-dot" cx="162" cy="46" r="5"/>
  <circle class="fig-dot" cx="192" cy="46" r="5"/>
  <circle class="fig-dot" cx="222" cy="46" r="5"/>
  <circle class="fig-dot" cx="252" cy="46" r="5"/>
  <text class="t-mono" x="351" y="50.5">profile.bin</text>
  <text class="t-title t-start" x="4" y="98">STREAMING</text>
  <rect class="fig-box" x="4" y="108" width="130" height="44" rx="4"/>
  <rect class="fig-box" x="286" y="108" width="130" height="44" rx="4"/>
  <path class="fig-line fig-line--accent" d="M37.53 124.5 A11 11 0 1 1 28 119 H35.2" marker-end="url(#arrow-accent)"/>
  <text class="t-start" x="50" y="134.5">Chronon</text>
  <path class="fig-line" d="M134 130 H284.5" marker-end="url(#arrow)"/>
  <circle class="fig-dot" cx="162" cy="130" r="5"/>
  <circle class="fig-dot" cx="192" cy="130" r="5"/>
  <circle class="fig-dot" cx="222" cy="130" r="5"/>
  <circle class="fig-dot" cx="252" cy="130" r="5"/>
  <text x="351" y="134.5">your code</text>
  <text class="t-title t-start" x="4" y="182">LIVE</text>
  <rect class="fig-box" x="4" y="192" width="130" height="44" rx="4"/>
  <rect class="fig-box" x="286" y="192" width="130" height="44" rx="4"/>
  <text x="69" y="218.5">Chronon</text>
  <path class="fig-line" d="M286 206 H135.5" marker-end="url(#arrow)"/>
  <text class="t-mono" x="210" y="199">sample()</text>
  <path class="fig-line" d="M134 226 H284.5" marker-end="url(#arrow)"/>
  <circle class="fig-dot" cx="207" cy="226" r="5"/>
  <path class="fig-line fig-line--accent" d="M319.53 208.5 A11 11 0 1 1 310 203 H317.2" marker-end="url(#arrow-accent)"/>
  <text class="t-start" x="332" y="218.5">your code</text>
</svg>
<figcaption>The round arrow is the sampling loop. Chronon runs it, or your code does and asks for each sample.</figcaption>
</figure>

**Batch** is for performance analysis. You give
[`profile_process()`](reference.md#chronon.profile_process) a PID, an output
path, and a duration, and it returns a
[`ProfileProcessJob`](reference.md#chronon.types.ProfileProcessJob) that you use
to check, cancel, or wait for the capture. You might profile a production
process for 30 seconds, copy the file to your laptop, and explore it there with
[`read_profile()`](reference.md#chronon.read_profile). Use this layer to compute
timing breakdowns, compare two runs, or
[export a flamegraph](how-to.md#how-to-export-profile-data-for-external-tools).

**Streaming** is for observing a process while it runs.
[`stream_process()`](reference.md#chronon.stream_process) samples in the
background, and you iterate over
[`SampleRecord`](reference.md#chronon.types.SampleRecord) objects and display,
aggregate, or discard each one, without a file. Use it for a dashboard that shows
what each thread is doing, a watchdog that reports a thread stuck in one
function, or an integration test that checks thread state.

**Live** gives you the most control. A
[`Profiler`](reference.md#chronon.types.Profiler) attaches once and stays
attached. Each call to [`sample()`](reference.md#chronon.types.Profiler.sample)
samples every thread once and returns the result. Use it to fit sampling into
your own event loop, or when the moment of each sample matters.

To profile the current process, use the wrappers
[`profile_self()`](reference.md#chronon.profile_self) and
[`stream_self()`](reference.md#chronon.stream_self). They call
`profile_process()` and `stream_process()` with `os.getpid()`.

---

## Samples, frames, and the sampling model

The basic unit of data in Chronon is the **sample**: a snapshot of one thread
at one instant. It records:

- which thread was observed (the OS thread ID)
- when it was observed (a timestamp)
- where the thread was in its code (the call stack, as a list of frames)
- what state the thread was in (a set of [status flags](#status-flags))

A capture collects many samples, and their distribution estimates where the
program spends time. If a function is the innermost one in 40% of the samples,
it accounts for about 40% of the sampled thread time. The
[sampling mode](#sampling-modes-and-what-they-filter) decides which samples
count.

### What `sample_count` means

Chronon samples in ticks. A **tick** is one sampling pass over all threads. Each
tick produces one sample per captured thread, all with the same timestamp. Four
ticks of a program with three threads look like this:

<figure class="chr-fig">
<svg viewBox="0 0 420 162" role="img" aria-labelledby="ticks-title ticks-desc">
  <title id="ticks-title">Each tick takes one sample of every thread</title>
  <desc id="ticks-desc">A grid of three threads and four ticks, twelve samples in all, each named after its leaf function. Thread A has parse, parse, parse, sleep; thread B has sleep, sleep, sleep, parse; thread C has sleep, parse, sleep, parse. The three samples of tick 3 are marked.</desc>
  <rect class="fig-box fig-box--accent" x="254" y="8" width="82" height="146" rx="7"/>
  <text class="t-sm" x="127" y="28">tick 1</text>
  <text class="t-sm" x="211" y="28">tick 2</text>
  <text class="t-sm" x="295" y="28">tick 3</text>
  <text class="t-sm" x="379" y="28">tick 4</text>
  <text class="t-start" x="4" y="59.5">thread A</text>
  <rect class="fig-box" x="90" y="40" width="74" height="30" rx="5"/>
  <text class="t-mono" x="127" y="59">parse</text>
  <rect class="fig-box" x="174" y="40" width="74" height="30" rx="5"/>
  <text class="t-mono" x="211" y="59">parse</text>
  <rect class="fig-box" x="258" y="40" width="74" height="30" rx="5"/>
  <text class="t-mono" x="295" y="59">parse</text>
  <rect class="fig-box" x="342" y="40" width="74" height="30" rx="5"/>
  <text class="t-mono t-off" x="379" y="59">sleep</text>
  <text class="t-start" x="4" y="97.5">thread B</text>
  <rect class="fig-box" x="90" y="78" width="74" height="30" rx="5"/>
  <text class="t-mono t-off" x="127" y="97">sleep</text>
  <rect class="fig-box" x="174" y="78" width="74" height="30" rx="5"/>
  <text class="t-mono t-off" x="211" y="97">sleep</text>
  <rect class="fig-box" x="258" y="78" width="74" height="30" rx="5"/>
  <text class="t-mono t-off" x="295" y="97">sleep</text>
  <rect class="fig-box" x="342" y="78" width="74" height="30" rx="5"/>
  <text class="t-mono" x="379" y="97">parse</text>
  <text class="t-start" x="4" y="135.5">thread C</text>
  <rect class="fig-box" x="90" y="116" width="74" height="30" rx="5"/>
  <text class="t-mono t-off" x="127" y="135">sleep</text>
  <rect class="fig-box" x="174" y="116" width="74" height="30" rx="5"/>
  <text class="t-mono" x="211" y="135">parse</text>
  <rect class="fig-box" x="258" y="116" width="74" height="30" rx="5"/>
  <text class="t-mono t-off" x="295" y="135">sleep</text>
  <rect class="fig-box" x="342" y="116" width="74" height="30" rx="5"/>
  <text class="t-mono" x="379" y="135">parse</text>
</svg>
<figcaption>Each box is one sample, labeled with its leaf function. A tick, in gold, adds one per thread.</figcaption>
</figure>

`sample_count` is the number of samples, so here it is 12. `parse` is in 6 of the
12 samples: 50% of the sampled thread time. The same definition applies to
`Profile.sample_count` and `ProfileRunResult.sample_count`. To count ticks
instead, count the distinct timestamps:

```python
import chronon

profile = chronon.read_profile("profile.bin")
ticks = len({sample.timestamp_us for sample in profile})
```

In filtered modes, threads that do not match are left out, so a tick can produce
fewer samples than there are threads, or none.

### Frames and their ordering

The **frames** of a sample are in innermost-first order. Index 0 is the leaf:
the function that was running when the sample was taken. The last frame is the
outermost caller, typically `<module>` in the main thread. This is the order in
which Chronon finds them, because CPython links each frame to its caller.

<figure class="chr-fig">
<svg viewBox="0 0 420 184" role="img" aria-labelledby="frame-order-title frame-order-desc">
  <title id="frame-order-title">One stack, numbered in two directions</title>
  <desc id="frame-order-desc">The stack main, process_data, sort_array, with the newest frame, sort_array, on top. In a file from profile_process(), sort_array is sample[0], process_data is sample[1] and main is sample[2]. In a file from chronon run, sort_array is sample[-1], process_data is sample[1] and main is sample[0].</desc>
  <text class="t-sm" x="72" y="20">from Python</text>
  <text class="t-mono" x="72" y="38">profile_process()</text>
  <text class="t-sm" x="356" y="20">from the CLI</text>
  <text class="t-mono" x="356" y="38">chronon run</text>
  <rect class="fig-box fig-box--accent" x="124" y="56" width="172" height="36" rx="5"/>
  <text class="t-mono t-start" x="136" y="79">sort_array</text>
  <text class="t-sm t-end" x="286" y="79">newest</text>
  <text class="t-mono t-accent t-end" x="112" y="79">sample[0]</text>
  <text class="t-mono t-accent t-start" x="308" y="79">sample[-1]</text>
  <rect class="fig-box" x="124" y="98" width="172" height="36" rx="5"/>
  <text class="t-mono t-start" x="136" y="121">process_data</text>
  <text class="t-mono t-end" x="112" y="121">sample[1]</text>
  <text class="t-mono t-start" x="308" y="121">sample[1]</text>
  <rect class="fig-box" x="124" y="140" width="172" height="36" rx="5"/>
  <text class="t-mono t-start" x="136" y="163">main</text>
  <text class="t-sm t-end" x="286" y="163">oldest</text>
  <text class="t-mono t-end" x="112" y="163">sample[2]</text>
  <text class="t-mono t-start" x="308" y="163">sample[0]</text>
</svg>
<figcaption>The same stack in two files. The leaf, in gold, comes first from Python and last from the CLI.</figcaption>
</figure>

!!! warning "Files from the CLI use the opposite order"

    `chronon run --format binary` stores the outermost caller first, and
    `read_profile()` returns the frames as they are stored, so the leaf is
    `sample[-1]`. State flags and timestamps are not affected.

    The reverse also holds: `chronon replay` and `chronon-query` expect the CLI's
    order. With a file from `profile_process()`, `replay` draws the stacks upside
    down and `chronon-query` reports callers as leaves.

    <figure class="chr-fig">
    <svg viewBox="0 0 420 250" role="img" aria-labelledby="upside-down-title upside-down-desc">
      <title id="upside-down-title">The flamegraph of a file with the wrong frame order</title>
      <desc id="upside-down-desc">Two flamegraphs that chronon replay makes from the same samples. From a CLI file, main is at the bottom, process_data is on it, and sort_array and validate are on top. From a Python file, sort_array and validate are at the bottom, and each has its own process_data and main on top.</desc>
      <text class="t-start" x="4" y="16">file from the CLI</text>
      <text class="t-warn t-start" x="4" y="146">file from Python: upside down</text>
      <rect class="fig-box" x="4" y="26" width="309" height="30" rx="3"/>
      <text class="t-mono t-start" x="14" y="45">sort_array</text>
      <rect class="fig-box" x="313" y="26" width="103" height="30" rx="3"/>
      <text class="t-mono t-start" x="318" y="45">validate</text>
      <rect class="fig-box" x="4" y="56" width="412" height="30" rx="3"/>
      <text class="t-mono t-start" x="14" y="75">process_data</text>
      <rect class="fig-box fig-box--accent" x="4" y="86" width="412" height="30" rx="3"/>
      <text class="t-mono t-start" x="14" y="105">main</text>
      <rect class="fig-box fig-box--accent" x="4" y="156" width="309" height="30" rx="3"/>
      <text class="t-mono t-start" x="14" y="175">main</text>
      <rect class="fig-box fig-box--accent" x="313" y="156" width="103" height="30" rx="3"/>
      <text class="t-mono t-start" x="318" y="175">main</text>
      <rect class="fig-box" x="4" y="186" width="309" height="30" rx="3"/>
      <text class="t-mono t-start" x="14" y="205">process_data</text>
      <rect class="fig-box" x="313" y="186" width="103" height="30" rx="3"/>
      <text class="t-mono t-start" x="318" y="205">process_data</text>
      <rect class="fig-box" x="4" y="216" width="309" height="30" rx="3"/>
      <text class="t-mono t-start" x="14" y="235">sort_array</text>
      <rect class="fig-box" x="313" y="216" width="103" height="30" rx="3"/>
      <text class="t-mono t-start" x="318" y="235">validate</text>
    </svg>
    <figcaption>The flamegraphs that <code>chronon replay</code> makes. With the wrong order, <code>main</code> is on top, once per leaf.</figcaption>
    </figure>

    To make a flamegraph from such a file,
    [export collapsed stacks](how-to.md#how-to-export-profile-data-for-external-tools).

### Status flags

Each sample carries flags that describe the thread's state when it was taken.
The [sampling modes](#sampling-modes-and-what-they-filter) use them to choose
samples, and you can use them in your own analysis:

| Flag | The thread or interpreter... | Collected when |
|------|------------------------------|----------------|
| `has_gil` | held the Global Interpreter Lock (GIL). In a free-threaded build: was attached to the interpreter | Always |
| `gil_requested` | was waiting for the GIL | The target runs Python 3.15 or Chronon-patched 3.12, in a build with a GIL |
| `on_cpu` | was running on a CPU. On Linux, also: was ready to run and waiting for a CPU | The mode is `SamplingMode.CpuOnly`, or the file comes from CLI `--mode cpu`, `--mode all`, or `--perf` |
| `cpu_unknown` | had a state that Chronon could not determine | The file comes from CLI `--perf`, which sets it on every sample |
| `has_exception` | had an active exception, either propagating or inside an `except` block | The target runs Python 3.15 |
| `in_gc` | belonged to an interpreter that was collecting garbage | Always |

A flag that was not collected is `False`. A profile without any `on_cpu` samples
therefore usually means that the mode did not collect CPU state.

Two flags need care. `in_gc` describes the whole interpreter, so it is set for
every thread of that interpreter, including those that do not run the collector.
When a stack crosses several [subinterpreters](how-to.md#how-to-profile-subinterpreters),
Chronon combines the flags of all of them.

Chronon reads the CPU state from `/proc` on Linux and through `proc_pidinfo` on
macOS. The other flags come from CPython's own thread and interpreter
structures.

### Live samples vs recorded samples

Live and recorded captures return different classes with the same basic content.
[Live data vs recorded data](#live-data-vs-recorded-data) compares them.

---

## Cumulative time vs self time

A function's cost has two parts: the work it does itself, and the work of the
functions it calls. Two measures separate them.

**Self time** (also called exclusive time) counts the samples in which the
function is the leaf frame. Use it to find the code that does the work.

**Cumulative time** (also called inclusive time) counts the samples in which the
function appears anywhere on the stack. Use it to find the callers that lead to
expensive work.

Suppose you profile a program with one thread and get 1,000 samples with these
stacks, written with the outermost caller first:

```
main;process_data;sort_array     600 samples
main;process_data;validate       200 samples
main;process_data                100 samples
main;setup                       100 samples
```

The time breakdown is:

| Function | Cumulative time | Self time |
|----------|----------------|-----------|
| `main` | 1,000 (100%) | 0 (0%) |
| `process_data` | 900 (90%) | 100 (10%) |
| `sort_array` | 600 (60%) | 600 (60%) |
| `validate` | 200 (20%) | 200 (20%) |
| `setup` | 100 (10%) | 100 (10%) |

<figure class="chr-fig">
<svg viewBox="0 0 420 178" role="img" aria-labelledby="self-time-title self-time-desc">
  <title id="self-time-title">Self time is the part of a frame with nothing on top</title>
  <desc id="self-time-desc">A flamegraph with callers at the bottom. main spans the whole width and is covered completely. On it are process_data and setup, and on process_data are sort_array and validate. Gold marks what has nothing on top: all of sort_array, validate and setup, and the last part of process_data, 10% of the samples.</desc>
  <rect class="fig-box fig-box--accent" x="4" y="34" width="247.2" height="44" rx="3"/>
  <rect class="fig-box fig-box--accent" x="251.2" y="34" width="82.4" height="44" rx="3"/>
  <rect class="fig-box" x="4" y="82" width="370.8" height="44" rx="3"/>
  <rect class="fig-box fig-box--accent" x="336.6" y="85" width="35.2" height="38" rx="2"/>
  <rect class="fig-box fig-box--accent" x="374.8" y="82" width="41.2" height="44" rx="3"/>
  <rect class="fig-box" x="4" y="130" width="412" height="44" rx="3"/>
  <text class="t-mono t-start" x="14" y="60">sort_array</text>
  <text class="t-mono" x="292.4" y="60">validate</text>
  <text class="t-mono t-start" x="14" y="108">process_data</text>
  <text class="t-mono" x="395.4" y="108" style="font-size:11px">setup</text>
  <text class="t-mono t-start" x="14" y="156">main</text>
  <text class="t-accent t-end" x="416" y="14">self time of process_data, 10%</text>
  <path class="fig-line fig-line--accent" d="M354.2 22 V96"/>
  <circle class="fig-dot" cx="354.2" cy="104" r="5"/>
</svg>
<figcaption>The width of a frame is its cumulative time. Gold is self time: nothing runs on top.</figcaption>
</figure>

`main` is on every stack but is never the leaf, so it has 100% cumulative time
and no self time. This is normal for an entry point.

Cumulative times add up to more than 100%, because one sample counts for every
function on its stack.

### When to use which

Start with **cumulative time** to learn which subsystem or endpoint takes the
longest. Then use **self time** to find the code inside it that does the work.

| Cumulative | Self | What it means | What to do |
|------------|------|---------------|------------|
| High | Low | The function's callees are expensive | Inspect the callees, or call them less |
| High | High | The function itself is expensive | Optimize its own code |

### Accessing timing data

A `Profile` gives you the samples, and you count them. See
[How to find out why your program is slow](how-to.md#how-to-find-out-why-your-program-is-slow)
for both measures in a few lines of code.

---

## Sampling modes and what they filter

A sampling mode tells Chronon which samples to keep. The filter runs during the
capture and uses the thread's status flags at that moment, so samples that a mode
discards cannot be recovered later.

### [`SamplingMode.All`](reference.md#chronon.types.SamplingMode) (the default)

Keeps every sample, whatever the thread was doing: computing, sleeping, or
waiting for I/O or the GIL. The profile shows elapsed time, also called
wall-clock time.

Despite its name, this mode matches the CLI's `--mode wall`. It does not collect
CPU state, so `on_cpu` stays `False`. The CLI's `--mode all` keeps the same
samples and adds the CPU state.

### [`SamplingMode.CpuOnly`](reference.md#chronon.types.SamplingMode)

Keeps a sample only if the operating system reports the thread as running
(`on_cpu` is true). Threads that sleep or wait for I/O or locks drop out. On
Linux, a thread that is ready to run and waits for a CPU also counts.

Comparing this profile with an `All` profile of the same workload shows where
the program waits: a function that is prominent in the wall-clock profile and
absent from the CPU profile spends its time off the CPU. Compare sample counts,
because the percentages of the two profiles have different totals. The guide has a
[worked example](../guide/concepts.md#comparing-wall-and-cpu-profiles).

### [`SamplingMode.GilOnly`](reference.md#chronon.types.SamplingMode)

Keeps a sample only if the thread holds the GIL, the lock that a thread needs to
execute Python bytecode in a standard build. Use this mode to find the code that
keeps other threads waiting.

A C extension that releases the GIL while it computes disappears from this
profile, even though it uses the CPU. The
[GIL mode](../guide/concepts.md#gil-mode) section of the guide shows an example
in which a NumPy function falls from about 60% of the CPU profile to about 1% of
the GIL profile.

### [`SamplingMode.Exception`](reference.md#chronon.types.SamplingMode)

Keeps a sample only if the thread has an active exception. Use it to see what
exception handling costs, for example in code that uses exceptions for control
flow.

This mode needs a target that runs Python 3.15, the first version that exposes
the exception state. On older versions the capture succeeds but contains no
samples.

### Modes and the CLI

| Python API | CLI flag |
|------------|----------|
| `SamplingMode.All` | `--mode wall` |
| `SamplingMode.CpuOnly` | `--mode cpu` |
| `SamplingMode.GilOnly` | `--mode gil` |
| `SamplingMode.Exception` | `--mode exception` |
| No equivalent | `--mode all` |

To analyze CPU flags across unfiltered samples in Python, capture with the CLI
and open the file with `read_profile()`. See
[CPU-bound or I/O-bound](how-to.md#how-to-understand-whether-your-code-is-cpu-bound-or-io-bound).

---

## The binary profile format and why it exists

`profile_process()` writes a file instead of returning a list of samples. There
are two reasons for the extra step.

**Collection must be fast.** A capture can take thousands of samples per second
next to the program it measures, and time spent on storing one sample delays the
next. Building Python objects for every frame would add allocations and garbage
collection to that loop. The binary writer stores each distinct string and frame
once, and encodes each stack as the difference from the thread's previous one.

**Analysis needs change.** One capture can answer many questions: self time,
cumulative time, activity per thread, flag percentages, or collapsed stacks. The
file keeps the samples, frames, timestamps, and flags, so you can ask a new
question without a new capture. It cannot supply data that the capture did not
collect, such as CPU state from a wall-clock capture or opcodes from a capture
without `opcodes=True`.

The workflow has three steps:

1. `profile_process()` writes the file from a background thread.
2. `job.wait()` returns when the file is complete.
3. `read_profile()` opens the file as a `Profile`, which you iterate over as often
   as you like.

For the file's structure (header, sample blocks, string and frame tables, and
optional zstd compression), see
[Internals: Binary Profile Format](../internals/binary-format.md).

---

## The job and stream lifecycle

The batch and streaming layers sample in a background thread. The object they
return controls that thread.

### Batch: `ProfileProcessJob`

`profile_process()` attaches to the target before it returns, so a wrong PID or a
missing permission raises an exception at once. It then returns a
[`ProfileProcessJob`](reference.md#chronon.types.ProfileProcessJob) while the
sampling continues in the background.

<figure class="chr-fig">
<svg viewBox="0 0 420 258" role="img" aria-labelledby="background-capture-title background-capture-desc">
  <title id="background-capture-title">The capture runs beside your script</title>
  <desc id="background-capture-desc">Time goes down. Your script calls profile_process(), which starts the sampling in Chronon and returns. Your script does its own work while the sampling runs. Then it calls wait(), which ends when profile.bin is written. After that it calls read_profile().</desc>
  <text class="t-sm t-start" x="2" y="16">time</text>
  <path class="fig-line fig-line--faint" d="M14 28 V252.5" marker-end="url(#arrow)"/>
  <text class="t-title" x="113" y="16">YOUR SCRIPT</text>
  <text class="t-title" x="343" y="16">CHRONON</text>
  <rect class="fig-box" x="38" y="28" width="150" height="34" rx="4"/>
  <text class="t-mono" x="113" y="49">profile_process()</text>
  <rect class="fig-box fig-box--muted" x="38" y="70" width="150" height="54" rx="4"/>
  <text x="113" y="101.5">your own work</text>
  <rect class="fig-box" x="38" y="132" width="150" height="80" rx="4"/>
  <text class="t-mono" x="113" y="176">wait()</text>
  <rect class="fig-box" x="38" y="220" width="150" height="34" rx="4"/>
  <text class="t-mono" x="113" y="241">read_profile()</text>
  <path class="fig-line" d="M188 45 H268.5" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="270" y="28" width="146" height="34" rx="4"/>
  <text x="343" y="49.5">starts sampling</text>
  <path class="fig-line fig-line--faint" d="M343 62 V166"/>
  <circle class="fig-dot" cx="343" cy="75" r="4"/>
  <circle class="fig-dot" cx="343" cy="88" r="4"/>
  <circle class="fig-dot" cx="343" cy="101" r="4"/>
  <circle class="fig-dot" cx="343" cy="114" r="4"/>
  <circle class="fig-dot" cx="343" cy="127" r="4"/>
  <circle class="fig-dot" cx="343" cy="140" r="4"/>
  <circle class="fig-dot" cx="343" cy="153" r="4"/>
  <text class="t-accent t-start" x="358" y="118.5">samples</text>
  <rect class="fig-box" x="270" y="166" width="146" height="34" rx="4"/>
  <text class="t-mono" x="343" y="187">profile.bin</text>
  <path class="fig-line" d="M270 183 H189.5" marker-end="url(#arrow)"/>
</svg>
<figcaption>The sampling runs beside your own work, and <code>wait()</code> ends when the file is ready.</figcaption>
</figure>

The job has four methods:

- **`poll()`** returns the current
  [`JobState`](reference.md#chronon.types.JobState) without blocking.
- **`snapshot(output=None)`** writes everything collected so far to a separate
  file and returns its `Path`. Sampling pauses during the write and then
  continues. Without an argument it numbers the files after the output path: `profile.001.bin`,
  `profile.002.bin`, and so on. The CLI's `--control` channel has the same
  command.
- **`cancel()`** asks the profiler to stop early and write the data collected so
  far. It does not wait.
- **`wait(timeout=None)`** blocks until the job finishes and returns a
  [`ProfileRunResult`](reference.md#chronon.types.ProfileRunResult) with the
  sample count, duration, and output path.

A job starts as `Pending`, becomes `Running`, and ends in one of three states:

| State | What happened | What `wait()` does |
|-------|---------------|--------------------|
| `Done` | The duration expired or the target exited | Returns the result |
| `Cancelled` | You called `cancel()` | Returns the result, or raises `RuntimeError` if the file could not be written |
| `Failed` | The capture or the file write failed | Raises the error |

If you open the output file too early, `read_profile()` raises `IOError`. If
`wait()` raises `TimeoutError`, the capture is still running, and you can call
`wait()` again or `cancel()`.

Keep a reference to the job. When the object is garbage collected, its capture
stops.

### Streaming: `ProcessRecordStream`

`stream_process()` returns a
[`ProcessRecordStream`](reference.md#chronon.types.ProcessRecordStream), which
is both an iterator and a context manager. Each step yields a
[`SampleRecord`](reference.md#chronon.types.SampleRecord) with the thread
snapshots of one tick. Use `with`, so that the capture stops when you leave the
block:

```python
import chronon

with chronon.stream_process(12345, duration_secs=5.0) as records:
    for record in records:
        print(record.timestamp_us, len(record.threads))
```

The iteration ends when the duration expires, the target exits, or you call
`close()`. Unlike the batch layer, the stream attaches in the background, so
attachment errors come from the loop.

The stream buffers up to 128 records. If your loop falls further behind than
that, sampling pauses until you read the next record.

### Self-profiling helpers

`profile_self()` starts a capture of the current process when you enter its
`with` block. When you leave, it cancels the capture and waits for the file:

```python
import chronon

with chronon.profile_self("output.bin") as job:
    sum(i * i for i in range(10_000_000))  # your workload runs here

profile = chronon.read_profile("output.bin")
```

`stream_self()` does the same for streaming and returns a `ProcessRecordStream`.

---

## Live data vs recorded data

Live and recorded samples have the same basic content. A stream groups the
samples of each tick in a `SampleRecord`. A `Profile` is one row of samples, each
with its own timestamp. A file can also hold more detail about each frame:

| | Live and streaming | Recorded |
|---|---|---|
| Comes from | `Profiler.sample()`, `SampleRecord.threads` | Iterating over a `Profile` |
| One thread's sample | [`ThreadSnapshot`](reference.md#chronon.types.ThreadSnapshot) | [`Sample`](reference.md#chronon.types.Sample) |
| Thread ID | `id` | `thread_id` |
| Frames | The `frames` list | The sample itself: iterate over it, index it, or call `len()` |
| One frame | [`FrameSnapshot`](reference.md#chronon.types.FrameSnapshot) | [`Frame`](reference.md#chronon.types.Frame) |
| Frame fields | `function`, `file`, `line`, `is_native` | The same, plus `end_line`, `column`, `end_column`, `opcode` |
| Status flags | All six | All six |
| Only here | `interpreter_id` | `process_id` |

### Live API: snapshot classes

A snapshot is a plain copy of the data. It stays valid after the target exits
and after you take the next sample.

`is_native` tells you whether a frame comes from Python code or from native code
(C, C++, or Rust). In a monitor, it separates "the thread is running Python"
from "the thread is deep in a C library". Native frames appear only if you
sample with `native=True`.

### Recorded API: classes with rich data

The four extra `Frame` fields give the exact expression and bytecode instruction
that was running. The positions come from CPython's line table. In a file from
`profile_process()`, the fields are `None` unless you pass `opcodes=True`, and
they are always `None` for native frames. A CLI capture records the opcode with
`--opcodes`, but no end position or column for Python frames.

Live frames never carry these fields. `stream_process()` accepts `opcodes=True`,
but its frames have nowhere to show the result.

---

## Native stack unwinding

By default, Chronon captures Python frames only. Time inside a C extension
appears at the Python line that called it, without the C functions.

Set `native=True` on [`profile_process()`](reference.md#chronon.profile_process),
[`stream_process()`](reference.md#chronon.stream_process), or
[`Profiler`](reference.md#chronon.types.Profiler) to capture both stacks.
Chronon finds CPython's eval loop in the native stack and puts
the Python frames in its place. The result is one stack that runs from your
Python code, through the interpreter and the extension, to the system libraries.

Native frames help when:

- a line that calls a C extension is hot, and you want to know which C function
  is responsible
- you want to see which routine a library chose, such as the BLAS function behind
  a NumPy call
- you want to see the interpreter's own work, such as object allocation or
  garbage collection

To read registers and native stacks, Chronon must briefly suspend the target's
threads for each sample. The default capture reads memory while they run. Native
capture therefore costs more and, at short intervals, collects fewer samples than
you asked for. For pure Python analysis, keep `native=False`.

For practical guidance, see
[Native Profiling](../guide/concepts.md#native-stack-unwinding). For the
mechanism, see [Internals: Native Unwinding](../internals/native-unwinding.md)
and [Internals: Hybrid Merging](../internals/hybrid-merging.md).

---

## Opcodes and bytecode-level profiling

A profile normally stops at the source line. Set `opcodes=True` in
[`profile_process()`](reference.md#chronon.profile_process) to also record which
bytecode instruction each frame was executing.

### What opcodes reveal

CPython compiles each line to one or more bytecode instructions. On Python 3.14,
`result = a + b * c` becomes:

```
LOAD_FAST_BORROW_LOAD_FAST_BORROW    a, b
LOAD_FAST_BORROW                     c
BINARY_OP                            *
BINARY_OP                            +
STORE_FAST                           result
```

If this line is hot, the opcodes and their column positions tell you whether the
time goes to the multiplication or to the addition.

<figure class="chr-fig">
<svg viewBox="0 0 420 130" role="img" aria-labelledby="operations-title operations-desc">
  <title id="operations-title">Which operation of the line is hot</title>
  <desc id="operations-desc">The line result = a + b * c. The multiplication covers b * c and has 80 samples. The addition covers a + b * c and has 20 samples. Both are BINARY_OP instructions.</desc>
  <text class="t-mono t-code t-start" x="4" y="28" textLength="237.6">result = a + b <tspan class="t-accent">*</tspan> c</text>
  <path class="fig-line fig-line--accent" d="M177.4 50 V58 H199"/>
  <path class="fig-line fig-line--accent" d="M218.2 58 H239.8 V50"/>
  <text class="t-mono t-code t-accent" x="208.6" y="66">*</text>
  <text class="t-accent t-start" x="258" y="62">multiply: 80 samples</text>
  <text class="t-mono t-off t-start" x="258" y="78">BINARY_OP</text>
  <path class="fig-line" d="M124.6 94 V102 H146.2"/>
  <path class="fig-line" d="M165.4 102 H239.8 V94"/>
  <text class="t-mono t-code" x="155.8" y="110">+</text>
  <text class="t-start" x="258" y="106">add: 20 samples</text>
  <text class="t-mono t-off t-start" x="258" y="122">BINARY_OP</text>
</svg>
<figcaption>Each bracket covers the operands of one operation. In this example, the multiplication is hot.</figcaption>
</figure>

They also show how well CPython optimizes the line. Since Python 3.11, the
interpreter replaces an instruction with a faster, specialized version when its
operands keep the same type. After a few runs with integers, the two operations
above become `BINARY_OP_MULTIPLY_INT` and `BINARY_OP_ADD_INT`. A hot operation
that still shows the generic `BINARY_OP` did not specialize.

### Accessing opcode data

Call `profile.has_opcodes()` to confirm that the file contains opcodes, then read
`Frame.opcode`, `Frame.column`, and `Frame.end_column`. See
[How to capture and analyze per-opcode hotspot data](how-to.md#how-to-capture-and-analyze-per-opcode-hotspot-data).

Opcode capture is off by default because it adds a small cost to each sample and
line numbers are enough for most work.

---

## Relationship to the CLI

The Python API and the `chronon` command are two interfaces to the same Rust
capture engine. These rows do the same job:

| Python API | CLI equivalent |
|------------|----------------|
| `profile_process(pid, "out.bin")` | `chronon run --pid <pid> --format binary -o out.bin` |
| `profile_process(pid, "out.bin", mode=SamplingMode.CpuOnly)` | `chronon run --pid <pid> --format binary --mode cpu -o out.bin` |
| `profile_process(pid, "out.bin", native=True)` | `chronon run --pid <pid> --format binary --native --show-python-runtime -o out.bin` |
| `stream_process(pid)` | None |
| `Profiler(pid).sample()` | `chronon dump --pid <pid>` |
| `read_profile("out.bin")` | `chronon replay out.bin`, which converts a CLI capture to another format |

The defaults differ. `profile_process()` waits 1,000 microseconds between
samples and stops after five seconds. `chronon run` samples 100 times per second
and continues until the target exits or you press Ctrl+C. With `native=True`, the
API also keeps the frames of the Python runtime, which the CLI hides unless you
pass `--show-python-runtime`.

Both write the same binary format, and `read_profile()` opens either file. The
[order of the frames](#frames-and-their-ordering) differs, however, so check it
before you use code written for one kind of file on the other.

The CLI produces the formats made for viewers: SVG flamegraphs, Gecko, Speedscope,
and others. The Python API gives you the samples themselves, for live inspection,
custom aggregations, and use with other Python data tools.

---

## See also

- **[Tutorial](tutorial.md)**: one small program, from capture to analysis.
- **[How-To Guides](how-to.md)**: recipes for specific tasks.
- **[API Reference](reference.md)**: every function, class, and enumeration.
- **[Profiling Modes](../guide/concepts.md#profiling-modes-and-thread-state)**: when to use
  the wall, CPU, GIL, and exception modes.
- **[Native Profiling](../guide/concepts.md#native-stack-unwinding)**: when and how
  to capture C extension frames.
- **[Internals: Sampling Python](../internals/sampling-python.md)**:
  how the sampling loop works.
- **[Internals: Binary Format](../internals/binary-format.md)**:
  structure of the binary profile file.
