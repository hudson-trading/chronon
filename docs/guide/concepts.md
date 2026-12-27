---
title: "Profiling Concepts"
description: "How sampling works, how to read a flamegraph, what the wall, CPU, and GIL modes keep, and which output format to choose."
---

# Concepts

This page explains the ideas behind Chronon: what a sample is, how to read a
flamegraph, which samples each mode keeps, and which output format suits which
task. The later sections cover child processes, stacks that change while Chronon
reads them, C code, and core dumps.

If you have not used Chronon yet, start with the [Tutorial](tutorial.md). For
options and defaults, see the [CLI Reference](cli-reference.md).


---


## Sampling profiling

A sampling profiler looks at a program at regular intervals and notes what it is
doing. Chronon does this from the outside: it runs as a separate process and reads
call stacks from the memory of the program that you profile, the **target**. A **call
stack** is the function that is executing, the function that called it, and so on up to
the start of the program. Each of these calls is a **frame**. One thread's stack at one
moment is a **sample**.

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 360 110" role="img" aria-labelledby="call-stack-title call-stack-desc">
  <title id="call-stack-title">A call stack grows and shrinks</title>
  <desc id="call-stack-desc">At the left, the code: main calls load and then parse. At the right, the call stack, with main at the bottom. The call to load puts load on top of main, and its return takes it away. The call to parse puts parse there, and its return takes it away too. Gold marks the call and the function that it puts on the stack.</desc>
  <rect class="fig-box fig-box--accent fig-only-1" x="10" y="59" width="140" height="22" rx="3"/>
  <rect class="fig-box fig-box--accent fig-only-1" x="10" y="59" width="140" height="22" rx="3" style="--at:1.6"/>
  <rect class="fig-box fig-box--accent fig-in-3" x="10" y="81" width="140" height="22" rx="3"/>
  <text class="t-mono t-start" x="18" y="52">def main():</text>
  <text class="t-mono t-start" x="47" y="74">load()</text>
  <text class="t-mono t-start" x="47" y="96">parse()</text>
  <text class="t-title" x="275" y="16">CALL STACK</text>
  <rect class="fig-box" x="200" y="71" width="150" height="32" rx="4"/>
  <text class="t-mono" x="275" y="91">main</text>
  <g class="fig-only-1">
    <rect class="fig-box fig-box--accent" x="200" y="32" width="150" height="32" rx="4"/>
    <text class="t-mono" x="275" y="52">load</text>
  </g>
  <g class="fig-only-2">
    <rect class="fig-box fig-box--muted" x="200" y="32" width="150" height="32" rx="4"/>
    <text class="t-sm" x="275" y="52">load returned</text>
  </g>
  <g class="fig-only-3">
    <rect class="fig-box fig-box--accent" x="200" y="32" width="150" height="32" rx="4"/>
    <text class="t-mono" x="275" y="52">parse</text>
  </g>
  <g class="fig-only-4">
    <rect class="fig-box fig-box--muted" x="200" y="32" width="150" height="32" rx="4"/>
    <text class="t-sm" x="275" y="52">parse returned</text>
  </g>
</svg>
<figcaption>A call puts a function on top of the stack. Its return takes it away.</figcaption>
</figure>

A function that takes more time appears in more samples. If `parse` is on the
stack in 300 of 1,000 samples, the program spent about 30% of the captured time in
`parse` or in functions that it called. Chronon measures time only. It does not record
memory usage, allocations, or leaks.

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 360 236" role="img" aria-labelledby="ten-samples-title ten-samples-desc">
  <title id="ten-samples-title">Ten samples of a program, and the flamegraph they add up to</title>
  <desc id="ten-samples-desc">Above, main calls load, parse, load and parse. Ten evenly spaced lines are the samples: 3, 2, 3 and 2 of them. Below, the flamegraph: main is as wide as 10 samples, load as 6, and parse as 4.</desc>
  <text class="t-title t-start" x="10" y="16">THE PROGRAM OVER TIME</text>
  <rect class="fig-box" x="11" y="76" width="338" height="32" rx="4"/>
  <rect class="fig-box" x="11" y="40" width="100" height="32" rx="4"/>
  <rect class="fig-box fig-line--accent" x="113" y="40" width="66" height="32" rx="4"/>
  <rect class="fig-box" x="181" y="40" width="100" height="32" rx="4"/>
  <rect class="fig-box fig-line--accent" x="283" y="40" width="66" height="32" rx="4"/>
  <path class="fig-tick" d="M27 32 V116 M61 32 V116 M95 32 V116 M129 32 V116 M163 32 V116 M197 32 V116 M231 32 V116 M265 32 V116 M299 32 V116 M333 32 V116"/>
  <path class="fig-tick fig-tick--on fig-blink" d="M27 32 V116 M61 32 V116 M95 32 V116" style="--at:0"/>
  <path class="fig-tick fig-tick--on fig-blink" d="M129 32 V116 M163 32 V116" style="--at:2"/>
  <path class="fig-tick fig-tick--on fig-blink" d="M197 32 V116 M231 32 V116 M265 32 V116" style="--at:4"/>
  <path class="fig-tick fig-tick--on fig-blink" d="M299 32 V116 M333 32 V116" style="--at:6"/>
  <rect class="fig-mask" x="159" y="82" width="42" height="20"/>
  <text class="t-mono" x="180" y="96">main</text>
  <rect class="fig-mask" x="43.6" y="46" width="34.8" height="20"/>
  <text class="t-mono" x="61" y="60">load</text>
  <rect class="fig-mask" x="125" y="46" width="42" height="20"/>
  <text class="t-mono" x="146" y="60">parse</text>
  <rect class="fig-mask" x="213.6" y="46" width="34.8" height="20"/>
  <text class="t-mono" x="231" y="60">load</text>
  <rect class="fig-mask" x="295" y="46" width="42" height="20"/>
  <text class="t-mono" x="316" y="60">parse</text>
  <text class="t-title t-start" x="10" y="150">THE FLAMEGRAPH</text>
  <rect class="fig-box" x="11" y="198" width="338" height="32" rx="4"/>
  <rect class="fig-box" x="11" y="162" width="202" height="32" rx="4"/>
  <rect class="fig-box" x="215" y="162" width="134" height="32" rx="4"/>
  <clipPath id="ten-samples-clip"><rect x="11" y="198" width="338" height="32" rx="4"/><rect x="11" y="162" width="202" height="32" rx="4"/><rect x="215" y="162" width="134" height="32" rx="4"/></clipPath>
  <g clip-path="url(#ten-samples-clip)">
    <g class="fig-in-1"><rect class="fig-bar" x="11" y="198" width="101.4" height="32"/><rect class="fig-bar" x="11" y="162" width="101" height="32"/></g>
    <g class="fig-in-2"><rect class="fig-bar" x="112.4" y="198" width="67.6" height="32"/><rect class="fig-bar fig-bar--accent" x="215" y="162" width="67" height="32"/></g>
    <g class="fig-in-3"><rect class="fig-bar" x="180" y="198" width="101.4" height="32"/><rect class="fig-bar" x="112" y="162" width="101" height="32"/></g>
    <g class="fig-in-4"><rect class="fig-bar" x="281.4" y="198" width="67.6" height="32"/><rect class="fig-bar fig-bar--accent" x="282" y="162" width="67" height="32"/></g>
  </g>
  <text class="t-mono" x="180" y="218">main</text>
  <text class="t-mono" x="112" y="182">load</text>
  <text class="t-mono t-start" x="225" y="182">parse</text>
  <text class="fig-in-4 t-end" x="339" y="182.5">4 of 10</text>
</svg>
<figcaption>Each gold line is one sample. <code>parse</code> is in 4 of the 10, so it gets 40% of the width.</figcaption>
</figure>

Every thread that runs Python code adds its own samples, even while it waits. In a
program with one busy thread and three sleeping ones, the sleeping threads supply
75% of the samples. The [profiling modes](#profiling-modes-and-thread-state) let you
leave them out.


## Controlling sample collection

A profile is an estimate, and it gets better with more samples. You get more samples
from a higher rate or a longer capture.

<figure class="chr-fig">
<svg viewBox="0 0 360 156" role="img" aria-labelledby="sample-count-title sample-count-desc">
  <title id="sample-count-title">More samples give a narrower estimate</title>
  <desc id="sample-count-desc">A function takes 30% of the time. In 95 of 100 captures, a profile of 100 samples shows 21% to 39%, one of 1,000 samples 27% to 33%, and one of 10,000 samples 29% to 31%.</desc>
  <text class="t-accent" x="200" y="16">really 30%</text>
  <text class="t-start" x="10" y="50.5">100 samples</text>
  <rect class="fig-box" x="146" y="32" width="108" height="28" rx="3"/>
  <text class="t-sm t-start" x="264" y="50">21% to 39%</text>
  <text class="t-start" x="10" y="92.5">1,000 samples</text>
  <rect class="fig-box" x="182" y="74" width="36" height="28" rx="3"/>
  <text class="t-sm t-start" x="228" y="92">27% to 33%</text>
  <text class="t-start" x="10" y="134.5">10,000 samples</text>
  <rect class="fig-box fig-box--accent" x="194" y="116" width="12" height="28" rx="3"/>
  <text class="t-accent t-start" x="216" y="134">29% to 31%</text>
  <path class="fig-line fig-line--accent fig-line--dash" d="M200 24 V152"/>
</svg>
<figcaption>What a profile usually reports for a function that really takes 30% of the time.</figcaption>
</figure>

### Sampling rate and overhead {#sampling-rate}

`--rate` sets the samples per second for each thread. The default is `100`, so a
capture of 10 seconds takes about 1,000 samples of each thread.

A higher rate separates events that occur within milliseconds of each other. A lower
rate reduces the overhead: the profiler uses less CPU, which matters when it shares a
machine with the target. With `--rate max`, Chronon does not sleep between samples at
all.

### Duration

Without `--duration`, Chronon profiles until the target exits or you press Ctrl+C.
For most performance work, a few seconds at the default rate are enough to find the
main bottlenecks. Take a longer capture if the program goes through different phases,
or if the function that interests you is a small part of the run.


## Flamegraphs

A flamegraph shows all the sampled call stacks in one picture. Each rectangle
represents a function, and its **width** is proportional to the number of samples in
which that function appeared on the stack. The horizontal position carries no
meaning, so do not read the graph as a timeline.

The example is a small pipeline that waits for data and then computes. It runs these
three steps three times:

```python
def run_pipeline():
    fetch_data()              # sleeps for 1.5 seconds
    parse_records(3_000_000)  # computes
    transform(6_000_000)      # computes
```

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/modes_wall.svg"
          aria-label="Wall mode flamegraph">
    <img src="../images/modes_wall.svg" alt="Wall mode flamegraph" />
  </object>
  <div class="caption">The pipeline at 1,000 samples per second: <code>fetch_data</code> has 88% of the 5,101 samples.</div>
</div>

Read it from the bottom up. The bottom rectangle, `all`, is the whole capture. Above
it is the entry point, `<module>`, and each rectangle was called by the one below
it. `run_pipeline` appears three times, because Chronon draws one rectangle for each
line that makes a call. The **top edge** shows the leaf functions: those that were
executing when Chronon took the sample.

<figure class="chr-fig">
<svg viewBox="0 0 360 150" role="img" aria-labelledby="self-time-title self-time-desc">
  <title id="self-time-title">The top edge of a flamegraph is where the time is spent</title>
  <desc id="self-time-desc">A flamegraph: main at the bottom, load and parse on it, and split on the left half of parse. A gold line follows the top edge: over load, up over split, and down to the open right half of parse, which is the time of parse itself.</desc>
  <rect class="fig-box" x="11" y="108" width="338" height="34"/>
  <text class="t-mono" x="180" y="129">main</text>
  <rect class="fig-box" x="11" y="74" width="158" height="34"/>
  <text class="t-mono" x="90" y="95">load</text>
  <rect class="fig-box" x="169" y="74" width="180" height="34"/>
  <text class="t-mono" x="259" y="95">parse</text>
  <rect class="fig-box" x="169" y="40" width="90" height="34"/>
  <text class="t-mono" x="214" y="61">split</text>
  <path class="fig-ring" d="M11 74 H169 V40 H259 V74 H349"/>
  <text class="t-accent" x="90" y="64">load itself</text>
  <text class="t-accent" x="214" y="30">split itself</text>
  <text class="t-accent" x="304" y="64">parse itself</text>
</svg>
<figcaption>The gold edge is where the time goes. <code>parse</code> spends half of its time in <code>split</code>.</figcaption>
</figure>

- **Wide rectangles at the top**: leaf functions with many samples, such as `fetch_data`.
  The time goes into these functions themselves.
- **Wide rectangles lower down**: callers whose callees account for many samples. Follow the
  stack upward to find those callees.
- **Narrow towers**: deep call chains with few samples. Their overall cost is usually small.

The graphs on this page are interactive, like the SVG file that Chronon writes. Hover
over a rectangle to see its file, line number, and sample count, click it to zoom in,
and press Ctrl+F to search for a function.


## Profiling modes and thread state

A thread can compute, sleep, wait for data, or wait for a lock. Chronon has five
profiling modes that treat these states differently, so each mode answers a different
question about your program:

<span id="choosing-a-mode"></span>

| Question | Mode |
|------------------------|------|
| Where is my program spending time? | `wall` (default) |
| What is using the CPU? | `cpu` |
| Which code holds the global interpreter lock (GIL)? | `gil` |
| What state was each thread in? | `all` |
| Where do exceptions cost the most? | `exception` |

Start with `wall`. It answers the broadest question and works in every situation.

The GIL lets only one thread at a time execute Python bytecode. C extensions can
release it while they compute, so that other threads can run.

<figure class="chr-fig">
<svg viewBox="0 0 360 170" role="img" aria-labelledby="modes-title modes-desc">
  <title id="modes-title">The samples that wall, CPU and GIL mode keep</title>
  <desc id="modes-desc">One thread runs Python code with the GIL, then NumPy with the GIL released, then sleeps. Of 12 samples, wall mode keeps all 12, CPU mode the 8 in which the thread computes, and GIL mode the 4 in which it holds the GIL.</desc>
  <text class="t-sm t-start" x="10" y="34">thread</text>
  <rect class="fig-box" x="63" y="8" width="94" height="44" rx="4"/>
  <text x="110" y="27">Python</text>
  <text class="t-sm" x="110" y="43">holds the GIL</text>
  <rect class="fig-box" x="159" y="8" width="94" height="44" rx="4"/>
  <text x="206" y="27">NumPy</text>
  <text class="t-sm" x="206" y="43">GIL released</text>
  <rect class="fig-box fig-box--muted" x="255" y="8" width="94" height="44" rx="4"/>
  <text x="302" y="34.5">sleeps</text>
  <text class="t-mono t-start" x="10" y="85">wall</text>
  <rect class="fig-fill" x="63" y="68" width="286" height="26" rx="4"/>
  <path class="fig-tick fig-tick--on" d="M74 74 v14 M98 74 v14 M122 74 v14 M146 74 v14 M170 74 v14 M194 74 v14 M218 74 v14 M242 74 v14 M266 74 v14 M290 74 v14 M314 74 v14 M338 74 v14"/>
  <text class="t-mono t-start" x="10" y="121">cpu</text>
  <rect class="fig-fill" x="63" y="104" width="190" height="26" rx="4"/>
  <path class="fig-tick fig-tick--on" d="M74 110 v14 M98 110 v14 M122 110 v14 M146 110 v14 M170 110 v14 M194 110 v14 M218 110 v14 M242 110 v14"/>
  <path class="fig-tick fig-tick--off" d="M266 114 v6 M290 114 v6 M314 114 v6 M338 114 v6"/>
  <text class="t-mono t-start" x="10" y="157">gil</text>
  <rect class="fig-fill" x="63" y="140" width="94" height="26" rx="4"/>
  <path class="fig-tick fig-tick--on" d="M74 146 v14 M98 146 v14 M122 146 v14 M146 146 v14"/>
  <path class="fig-tick fig-tick--off" d="M170 150 v6 M194 150 v6 M218 150 v6 M242 150 v6 M266 150 v6 M290 150 v6 M314 150 v6 M338 150 v6"/>
</svg>
<figcaption>One thread runs Python, then NumPy, then sleeps. Gold marks the samples that each mode keeps.</figcaption>
</figure>

### Wall-clock mode

Wall-clock mode (`--mode wall`) records samples regardless of thread state, so it
includes Python execution, I/O waits, lock waits, and sleep. The profile estimates
where elapsed time goes, as a clock on the wall would measure it.

The [graph of the pipeline](#flamegraphs) was captured in this mode. `fetch_data`
has 4,500 samples, which at 1,000 samples per second is the 4.5 seconds that its
three sleeps take. It uses almost no CPU, but whoever waits for the result
waits for those 4.5 seconds too.

### CPU mode

CPU mode (`--mode cpu`) keeps a sample only if the operating system reports the thread
as running. It excludes threads that sleep, block on I/O, or wait for the GIL. On Linux,
a thread that is ready to run but waiting for a free CPU also counts as running.

In CPU mode, the same pipeline loses `fetch_data`, because its thread sleeps there.
Only the work in `parse_records` and `transform` remains, and the total falls from
5,101 samples to 640:

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/modes_cpu.svg"
          aria-label="CPU mode flamegraph">
    <img src="../images/modes_cpu.svg" alt="CPU mode flamegraph" />
  </object>
  <div class="caption">CPU mode: the same program without <code>fetch_data</code>, 640 samples.</div>
</div>

### Wall time vs CPU time {#comparing-wall-and-cpu-profiles}

Compare the number of samples, because the percentages in the two graphs have
different totals. In the pipeline, `transform` rises from 6% in wall mode to 55% in
CPU mode, although it did the same work in both runs. Its sample count hardly changes:

| Function | Wall mode | CPU mode |
|----------|-----------|----------|
| `fetch_data` | 4,500 samples (88%) | none |
| `parse_records` | 266 samples (5%) | 284 samples (44%) |
| `transform` | 331 samples (6%) | 350 samples (55%) |

A function that keeps its samples in CPU mode computes. To make it faster, improve
the algorithm or the code. A function that loses them waits. Look in its stack for
I/O, locks, or sleeps, which you can shorten with async I/O, connection pools, or
caches. A function that keeps only some of them does both.

### GIL mode

GIL mode (`--mode gil`) records a sample only while the thread holds the
lock. In a multithreaded program, the code that dominates this profile is the code
that can keep the other threads waiting.

Free-threaded builds have no such lock. There, GIL mode keeps the threads that are
active in the interpreter.

Consider a program that multiplies matrices with NumPy and then adds up numbers in a
pure-Python loop. In CPU mode, `matrix_multiply` has the larger share:

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/gil_cpu.svg"
          aria-label="CPU mode flamegraph for GIL demo">
    <img src="../images/gil_cpu.svg" alt="CPU mode flamegraph for GIL demo" />
  </object>
  <div class="caption">CPU mode: <code>matrix_multiply</code> has 62% of the samples and <code>python_aggregation</code> 38%.</div>
</div>

In GIL mode, it nearly vanishes:

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/gil_gil.svg"
          aria-label="GIL mode flamegraph">
    <img src="../images/gil_gil.svg" alt="GIL mode flamegraph" />
  </object>
  <div class="caption">GIL mode: <code>matrix_multiply</code> falls to 1% and <code>python_aggregation</code> rises to 99%.</div>
</div>

NumPy releases the GIL while BLAS, its linear algebra library, multiplies the
matrices, so other Python threads could run during that time. `python_aggregation`
holds the GIL for virtually all of its execution, and other threads must wait for it.

The CPU shares depend on the number of threads that BLAS uses. These captures ran
with `OPENBLAS_NUM_THREADS=4`.

### All mode

All mode (`--mode all`) records every sample, like wall mode, and adds the state of
each thread: whether it holds the GIL, whether it is on the CPU or idle, and
whether garbage collection is running. Use it with the `binary` format, to keep that
state for later. The `gecko` format always records it, so omit `--mode` there.

### Exception mode

Exception mode (`--mode exception`) records samples only when a thread has
an active exception: while the exception propagates, and while an `except` block
handles it. A `finally` block counts only when an exception passes through it.
This mode requires **Python 3.15**.


## Output formats

A flamegraph adds up the whole capture. Other formats keep the order of events, feed
another tool, or save the samples for later. Chronon writes eight formats, and the
default, `flamegraph`, is the right start.

### Choosing a format

| Situation | Format |
|-----------|--------|
| First look at a performance problem, or a graph to share | `flamegraph` |
| Understanding behavior over time | `gecko` |
| GIL contention in multithreaded code | `gecko` |
| Callers and callees of a specific function | `speedscope` |
| Capture once, then convert to several formats | `binary` |
| Inspecting timelines or combining with other Perfetto data | `chrometrace` |
| Custom scripts or FlameGraph toolchain pipelines | `stackcollapse` |
| Existing pprof analysis pipelines | `pprof` |
| Continuous or centralized profiling | `pyroscope` |

### Flamegraph

The default format is a self-contained, interactive SVG that opens in any
web browser and needs no other tool. Its subtitle shows the user, host, and command
line of the capture, so check it before you share the file.

### Gecko (Firefox Profiler)

[Firefox Profiler](https://profiler.firefox.com/) reads this JSON file and shows
timelines, call trees, flamegraphs, and markers for the GIL, the CPU, and garbage
collection. Use it to see how a program changes over time, or which thread held the
GIL and when.

### Speedscope

JSON output for [Speedscope](https://www.speedscope.app/). It has three
views: Time Order (chronological), Left Heavy (grouped stacks), and Sandwich
(callers and callees of a function). Choose it for the Sandwich view, or if you
prefer Speedscope's interface.

### Binary

A compact, compressed format that cannot be viewed directly. Use it to save a capture,
for example in production, and convert it later to any of the viewable formats with
`chronon replay`.

The current reader accepts only format v5. For archived captures, see
[Binary format compatibility](how-to.md#binary-format-compatibility).

### Perfetto trace

Streaming protobuf output for [Perfetto](https://ui.perfetto.dev/). It shows
samples as a timeline of slices that you can scrub through. Use it to
see how the work of several threads lines up in time, or to combine Chronon
samples with other data in Perfetto.

### Stackcollapse

A plain-text "collapsed stacks" format for Brendan Gregg's
[FlameGraph toolchain](https://github.com/brendangregg/FlameGraph) and
similar tools. Each line is a semicolon-separated stack with a sample
count. Use it with custom analysis scripts or tools that accept collapsed stacks.

### pprof

The standard gzip-compressed pprof protobuf output for `go tool pprof`, Grafana,
and other pprof-compatible tools. Chronon aggregates identical stacks as it
samples, so memory use depends on unique frames and stacks rather than sample
count. The profile records both sample counts and sampled time in
nanoseconds, and includes the source file and line for each symbolized frame.

See [Analyze profiles with pprof](how-to.md#how-to-analyze-profiles-with-pprof)
for capture, replay, and viewer commands.

### Pyroscope

Chronon sends pprof data for short time windows to a Grafana Pyroscope server
during the capture. Use it for continuous profiling, or to collect the profiles of
many machines in one place. Repeat `--format` to write one local file from the same
samples, as in `-f flamegraph -f pyroscope`.

See [Send profiles to Pyroscope](how-to.md#how-to-send-profiles-to-pyroscope)
for a local server and upload example. If your application publishes OpenTelemetry
context, Chronon can also
[link the samples to its spans](how-to.md#how-to-link-pyroscope-profiles-to-opentelemetry-spans).

### Sample timing

This section explains how each format turns samples into time. You need it only to
interpret durations closely or to process the files yourself.

Chronon measures the average interval between sampling passes. One pass reads every
thread once. The average leaves out the time that you pause the capture and the time
spent on [control-channel snapshots](#runtime-control-channel).

| Format | Use of time |
|---|---|
| Flamegraph, stackcollapse | Sample counts only |
| Speedscope, pprof | Each sample lasts one average interval |
| Gecko | Recorded timestamps. Sample weights are relative to the interval in the file header |
| Perfetto | Recorded timestamps. A gap of more than two intervals ends the previous stack one interval after its last sample |
| Pyroscope | Each new upload uses the current average. Earlier uploads stay fixed |

A merged replay keeps the interval of each process, so Gecko weights can be
fractional when the intervals differ. Downsampling increases the interval and keeps
the original timestamps. Chronon does not add empty stacks for elapsed
time. Pauses and filtered samples appear as gaps in Perfetto.


## Subprocess orchestration

Web servers and data pipelines often do their work in child processes. Chronon
profiles one process, so by default you see only the parent, which mostly waits. With
`--subprocesses`, Chronon watches for new descendants and starts one **child profiler**
for each Python process that it finds. The one that you started is the **root
profiler**.

A child profiler uses the same capture options as the root profiler and writes its
own file. The child's PID goes before the extension, so `profile.svg` becomes
`profile.45678.svg`. Add `--merge` to combine the whole tree in one file.

By default, Chronon looks for new children every 500 ms, so it can miss a process that
lives for a shorter time. When profiling completes, the root profiler asks the child
profilers to stop and gives them up to 30 seconds to write their output.

[Perf mode](#perf-mode) (`--perf`) works differently. The kernel follows child
processes itself, so their samples go into the root profiler's output and Chronon
starts no child profilers.

For the options, see [How to profile subprocesses](how-to.md#how-to-profile-subprocesses).
For the implementation, see
[Internals: Subprocess Tracking](../internals/subprocess-tracking.md).


## Runtime control channel

A long capture does not have to run unattended. With `--control`, another process can
send commands to Chronon while it profiles: `snapshot` writes the data collected so
far, `disable` and `enable` pause and resume the capture, and `stop` ends it.

This lets a script decide what to record. It can pause the capture during a phase that
does not matter, or take a snapshot every hour from a service that never exits.
Each snapshot goes to a numbered file, and the capture continues.

<figure class="chr-fig">
<svg viewBox="0 0 360 140" role="img" aria-labelledby="snapshot-files-title snapshot-files-desc">
  <title id="snapshot-files-title">What each file of a controlled capture holds</title>
  <desc id="snapshot-files-desc">A capture receives snapshot, snapshot and stop. The first file, profile.001.svg, holds the first 4 samples, the second, profile.002.svg, the first 8, and the final profile.svg all 12.</desc>
  <text class="t-mono t-start" x="10" y="54">profile.001.svg</text>
  <rect class="fig-fill" x="130" y="38" width="72" height="24"/>
  <path class="fig-tick fig-tick--on" d="M139 44 v12 M157 44 v12 M175 44 v12 M193 44 v12"/>
  <path class="fig-line" d="M202 24 V62"/>
  <text class="t-mono" x="202" y="16">snapshot</text>
  <text class="t-mono t-start" x="10" y="90">profile.002.svg</text>
  <rect class="fig-fill" x="130" y="74" width="144" height="24"/>
  <path class="fig-tick fig-tick--on" d="M139 80 v12 M157 80 v12 M175 80 v12 M193 80 v12 M211 80 v12 M229 80 v12 M247 80 v12 M265 80 v12"/>
  <path class="fig-line" d="M274 24 V98"/>
  <text class="t-mono" x="274" y="16">snapshot</text>
  <text class="t-mono t-start" x="10" y="126">profile.svg</text>
  <rect class="fig-fill" x="130" y="110" width="216" height="24"/>
  <path class="fig-tick fig-tick--on" d="M139 116 v12 M157 116 v12 M175 116 v12 M193 116 v12 M211 116 v12 M229 116 v12 M247 116 v12 M265 116 v12 M283 116 v12 M301 116 v12 M319 116 v12 M337 116 v12"/>
  <path class="fig-line" d="M346 24 V134"/>
  <text class="t-mono t-end" x="350" y="16">stop</text>
</svg>
<figcaption>Every file holds all the samples since the start of the capture.</figcaption>
</figure>

Commands travel over one of two transports. A **FIFO** is a named pipe that any shell
can write to, but Chronon sends no reply. A **Unix socket** answers each command with
one line. Use it when a script must know that a snapshot was written.

For examples, see
[How to use the control channel](how-to.md#how-to-use-the-control-channel-for-runtime-commands).
The Python API offers snapshots without a channel, through
[`ProfileProcessJob.snapshot()`](../python-api/reference.md#chronon.types.ProfileProcessJob.snapshot).


## Local variable inspection

`chronon dump --locals` shows the arguments and local variables of each Python frame,
and the globals of module-level frames. Chronon reads the values from the target's
memory and runs no code in the target. The same inspection works for live processes
and core dumps. In a live Python 3.15 or patched 3.12 process, Chronon also writes one
small bookmark. See
[What Chronon writes to the target](../internals/index.md#what-chronon-writes-to-the-target).

Chronon truncates large or deeply nested objects and marks circular references.


## Blocking vs non-blocking sampling

By default, Chronon reads a stack while the program keeps running. This **non-blocking**
mode does not stop the target, but the stack can change halfway through the read.
The result is a **torn stack**: a mix of frames that never formed one call chain.

<figure class="chr-fig">
<svg viewBox="0 0 360 160" role="img" aria-labelledby="torn-stack-title torn-stack-desc">
  <title id="torn-stack-title">A torn stack</title>
  <desc id="torn-stack-desc">Three stacks. Before, the program is in parse, called by load, called by main. After, it is in write, called by save, called by main. Between them is what Chronon read: parse from the first stack, and save and main from the second. A crack separates parse from save, because save never called parse.</desc>
  <text x="55" y="16">before</text>
  <text x="180" y="16">Chronon read</text>
  <text x="305" y="16">after</text>
  <rect class="fig-box" x="10" y="26" width="90" height="32" rx="4"/>
  <text class="t-mono" x="55" y="46">parse</text>
  <rect class="fig-box" x="10" y="74" width="90" height="32" rx="4"/>
  <text class="t-mono" x="55" y="94">load</text>
  <rect class="fig-box" x="10" y="122" width="90" height="32" rx="4"/>
  <text class="t-mono" x="55" y="142">main</text>
  <rect class="fig-box" x="135" y="26" width="90" height="32" rx="4"/>
  <text class="t-mono" x="180" y="46">parse</text>
  <rect class="fig-box fig-box--accent" x="135" y="74" width="90" height="32" rx="4"/>
  <text class="t-mono" x="180" y="94">save</text>
  <rect class="fig-box fig-box--accent" x="135" y="122" width="90" height="32" rx="4"/>
  <text class="t-mono" x="180" y="142">main</text>
  <rect class="fig-box fig-box--accent" x="260" y="26" width="90" height="32" rx="4"/>
  <text class="t-mono" x="305" y="46">write</text>
  <rect class="fig-box fig-box--accent" x="260" y="74" width="90" height="32" rx="4"/>
  <text class="t-mono" x="305" y="94">save</text>
  <rect class="fig-box fig-box--accent" x="260" y="122" width="90" height="32" rx="4"/>
  <text class="t-mono" x="305" y="142">main</text>
  <path class="fig-line" d="M100 42 H133.5" marker-end="url(#arrow)"/>
  <path class="fig-line" d="M260 90 H226.5" marker-end="url(#arrow)"/>
  <path class="fig-line" d="M260 138 H226.5" marker-end="url(#arrow)"/>
  <path class="fig-box fig-box--warn" d="M130 66 L140 63 L150 69 L160 63 L170 69 L180 63 L190 69 L200 63 L210 69 L220 63 L230 66"/>
</svg>
<figcaption>The program moved on during the read. <code>save</code> never called <code>parse</code>.</figcaption>
</figure>

Chronon retries when it detects one, and drops the sample if every retry fails.

Some damaged stacks go unnoticed, mostly in generators and coroutines. On Python 3.13
and 3.14, a sample can lose its callers and then sits directly on `all` in a flamegraph.
On Python 3.15, a generator that yields during the read can disappear from the sample,
and its time goes to the function that consumes it.

**Blocking** mode (`--blocking`) stops each thread, reads its stack, and lets it
continue. The stack cannot change during the read, but the target runs slower and
Chronon usually collects fewer samples per second.

Use blocking mode for programs that spend their time in generators or async code.
Otherwise, stay with the default unless a profile loses more than a few percent of its
samples.
[How to use blocking mode](how-to.md#how-to-use-blocking-mode-for-consistent-stacks)
shows how to measure the loss.

For the details of how Chronon stops a thread, see
[Internals: Blocking vs Non-blocking](../internals/blocking-mode.md).


## Native stack unwinding

By default, Chronon captures Python frames only. When a Python function calls into a C
extension, the time spent in C code is attributed to its Python caller. This is usually
all you need.

With `--native`, Chronon captures **hybrid stacks**: each sample combines the native
stack (C, C++, and Rust) with the Python frames. To join them, Chronon finds CPython's
eval loop in the native stack and puts the matching Python frames in
its place.

In the following graph, `compute_risk` calls NumPy's `svd`, where a Python-only stack
would end. The hybrid stack continues into LAPACK, the library that does the
computation:

<div class="flamegraph-embed flamegraph-embed--scrollable">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/native_hybrid.svg"
          aria-label="Hybrid flamegraph showing Python and native frames">
    <img src="../images/native_hybrid.svg" alt="Hybrid flamegraph showing Python and native frames" />
  </object>
  <div class="caption">With <code>--native</code>: the LAPACK routine <code>dgesdd</code> accounts for 84% of the samples, and <code>dgebrd</code> inside it for 38%.</div>
</div>

Use hybrid stacks when a Python function spends its time inside an extension and you
want to know which native functions do the work. By default, Chronon hides the
frames of the Python runtime. Add `--show-python-runtime` to study the interpreter's
own overhead.

Each sample costs more, because Chronon stops the thread, copies its registers and
stack, and **unwinds** the copy: it works out from the raw memory which functions had
called each other. For pure Python code, the default mode is faster and gives
cleaner output.

To compare the two kinds of stack for this program, see
[How to capture hybrid Python + native stacks](how-to.md#how-to-capture-hybrid-python-native-stacks).
For implementation details, see
[Internals: Native Stack Unwinding](../internals/native-unwinding.md) and
[Internals: Hybrid Merging](../internals/hybrid-merging.md).

### Perf mode

On Linux 6.0 or newer, `--perf` replaces Chronon's own sampler with the kernel's perf
events. The kernel interrupts each thread while it runs on a CPU, and Chronon turns the
recorded stacks into the usual output formats. One graph can then show Python, native,
and kernel frames together.

<figure class="chr-fig">
<svg viewBox="0 0 360 142" role="img" aria-labelledby="stack-depth-title stack-depth-desc">
  <title id="stack-depth-title">How deep each option looks</title>
  <desc id="stack-depth-desc">The same moment, captured three times. The default shows the Python function load. With --native, the C function read stands on it. With --perf, the kernel function vfs_read stands on both. Gold marks the layer that each option adds.</desc>
  <text class="t-start" x="10" y="100.5">Python</text>
  <text class="t-start" x="10" y="64.5">C</text>
  <text class="t-start" x="10" y="28.5">kernel</text>
  <rect class="fig-box fig-box--accent" x="64" y="80" width="90" height="32" rx="4"/>
  <text class="t-mono" x="109" y="100">load</text>
  <text class="t-mono" x="109" y="132">default</text>
  <rect class="fig-box" x="162" y="80" width="90" height="32" rx="4"/>
  <text class="t-mono" x="207" y="100">load</text>
  <rect class="fig-box fig-box--accent" x="162" y="44" width="90" height="32" rx="4"/>
  <text class="t-mono" x="207" y="64">read</text>
  <text class="t-mono" x="207" y="132">--native</text>
  <rect class="fig-box" x="260" y="80" width="90" height="32" rx="4"/>
  <text class="t-mono" x="305" y="100">load</text>
  <rect class="fig-box" x="260" y="44" width="90" height="32" rx="4"/>
  <text class="t-mono" x="305" y="64">read</text>
  <rect class="fig-box fig-box--accent" x="260" y="8" width="90" height="32" rx="4"/>
  <text class="t-mono" x="305" y="28">vfs_read</text>
  <text class="t-mono" x="305" y="132">--perf</text>
</svg>
<figcaption>The same moment, three times. Each option adds the layer in gold.</figcaption>
</figure>

Use it when the time goes into system calls or other kernel work. It measures CPU time
only, so waits do not appear. Python functions appear by name if the interpreter runs
with perf support, which Chronon turns on for the commands that it starts. See
[CLI Reference: Perf mode](cli-reference.md#perf-mode) for the requirements and
[Internals: Sampling with `--perf`](../internals/perf-mode.md) for the implementation.


## Core dump analysis

When a process crashes, the operating system can write a **core dump**: a copy of the
process's memory at that moment. `chronon dump --core` extracts the Python stacks from
it, so you can see where the program was even though it is gone. This feature is
available on **Linux only**.

Core dumps and live processes share the same code path. If Chronon can profile a
running process, it can analyze a core dump from the same Python version.

A core dump does not contain everything. Chronon also reads the original Python binary
and the shared libraries that the process had loaded, at their original paths, so
analyze the file on the machine that wrote it if you can.

For the steps, see [How to analyze a core dump](how-to.md#how-to-analyze-a-core-dump).
For core-file parsing, memory mapping, and symbol discovery, see
[Internals: Core Dumps](../internals/core-dumps.md).


## Python version compatibility

| Python Version | Standard | Free-threaded |
|----------------|----------|---------------|
| 3.12           | Patched builds only | N/A    |
| 3.13           | Yes      | Yes           |
| 3.14           | Yes      | Yes           |
| 3.15           | Yes      | Yes           |

To read a Python process from the outside, Chronon must know where CPython keeps each
field in memory. CPython publishes this in a table of debug offsets. Upstream CPython
3.13 through 3.15 are supported. Upstream CPython 3.12 does not publish the complete
table, so only Chronon-patched 3.12 builds work. Earlier versions are not supported.

The layout of the table changes between minor versions, so Chronon supports
a new Python version only after that version has been validated and enabled explicitly.

## See also

- [How-To Guides](how-to.md): apply these ideas to a specific problem
- [CLI Reference](cli-reference.md): the options behind each mode and format
- [How Chronon Works](../internals/index.md): what happens inside the profiler
