---
description: "Install Chronon, take a first profile of a Python program, and find the guide page for your task."
---

<div class="chr-dawn" markdown>

# User Guide

</div>

Chronon shows where a program spends its time. It is a sampling profiler: it takes
many snapshots of the program's call stacks and adds them up, so the functions that
take the most time stand out.

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 420 226" role="img" aria-labelledby="snapshots-title snapshots-desc">
  <title id="snapshots-title">Three snapshots add up to a flamegraph</title>
  <desc id="snapshots-desc">Three snapshots of a program, 0.01 seconds apart. run_pipeline is in all three. On top of it is load in the first, and transform in the other two. Below, they appear next to each other and equal neighbors join, so transform becomes twice as wide as load.</desc>
  <text class="t-title t-start" x="14" y="16">3 SNAPSHOTS OF YOUR PROGRAM</text>
  <text class="t-sm" x="78" y="39">0.01 s</text>
  <rect class="fig-box" x="14" y="48" width="128" height="30" rx="3"/>
  <text class="t-mono" x="78" y="67">load</text>
  <rect class="fig-box" x="14" y="82" width="128" height="30" rx="3"/>
  <text class="t-mono" x="78" y="101">run_pipeline</text>
  <text class="t-sm" x="210" y="39">0.02 s</text>
  <rect class="fig-box fig-box--accent" x="146" y="48" width="128" height="30" rx="3"/>
  <text class="t-mono" x="210" y="67">transform</text>
  <rect class="fig-box" x="146" y="82" width="128" height="30" rx="3"/>
  <text class="t-mono" x="210" y="101">run_pipeline</text>
  <text class="t-sm" x="342" y="39">0.03 s</text>
  <rect class="fig-box fig-box--accent" x="278" y="48" width="128" height="30" rx="3"/>
  <text class="t-mono" x="342" y="67">transform</text>
  <rect class="fig-box" x="278" y="82" width="128" height="30" rx="3"/>
  <text class="t-mono" x="342" y="101">run_pipeline</text>
  <text class="t-title t-start" x="14" y="146">ADDED UP: THE FLAMEGRAPH</text>
  <g class="fig-in-1">
    <rect class="fig-box" x="14" y="158" width="128" height="30" rx="3"/>
    <text class="t-mono" x="78" y="177">load</text>
    <rect class="fig-box" x="14" y="192" width="128" height="30" rx="3"/>
    <text class="t-mono" x="78" y="211">run_pipeline</text>
  </g>
  <g class="fig-in-2">
    <rect class="fig-box fig-box--accent" x="146" y="158" width="128" height="30" rx="3"/>
    <text class="t-mono" x="210" y="177">transform</text>
    <rect class="fig-box" x="146" y="192" width="128" height="30" rx="3"/>
    <text class="t-mono" x="210" y="211">run_pipeline</text>
  </g>
  <g class="fig-in-3">
    <rect class="fig-box fig-box--accent" x="278" y="158" width="128" height="30" rx="3"/>
    <text class="t-mono" x="342" y="177">transform</text>
    <rect class="fig-box" x="278" y="192" width="128" height="30" rx="3"/>
    <text class="t-mono" x="342" y="211">run_pipeline</text>
  </g>
  <g class="fig-in-4">
    <rect class="fig-mask" x="12" y="156" width="396" height="68"/>
    <rect class="fig-box" x="14" y="158" width="128" height="30" rx="3"/>
    <text class="t-mono" x="78" y="177">load</text>
    <rect class="fig-box fig-box--accent" x="146" y="158" width="260" height="30" rx="3"/>
    <text class="t-mono t-start" x="160" y="177">transform</text>
    <text class="t-end" x="392" y="177.5">2 of 3 snapshots</text>
    <rect class="fig-box" x="14" y="192" width="392" height="30" rx="3"/>
    <text class="t-mono" x="210" y="211">run_pipeline</text>
  </g>
</svg>
<figcaption>A snapshot shows the running function on top of its caller. <code>transform</code> is in two of three, so it is twice as wide as <code>load</code>.</figcaption>
</figure>

Chronon runs as a separate process and reads the memory of your program, the
**target**. The target needs no code changes, agents, or restart, and by default its
threads keep running. With `--blocking`, or `--native` for C, C++, and Rust code,
Chronon does suspend them briefly. The overhead depends on the options and the sample
rate. See
[Blocking vs non-blocking sampling](concepts.md#blocking-vs-non-blocking-sampling).

Chronon is written in Rust. It supports upstream CPython 3.13 through 3.15 on Linux and
macOS, including free-threaded builds. CPython 3.12 requires Chronon's debug-offset
patch. See [Python version compatibility](concepts.md#python-version-compatibility).


## Quick start

Profile a program from start to finish:

```bash
chronon run -- python3 pipeline.py
```

Chronon writes a flamegraph to `profile.svg`. Open it in a browser. The wider a
rectangle, the more time its function took. Click one to zoom into its call path.

Attach to a program that is already running, for 30 seconds:

```bash
chronon run --pid 12345 --duration 30
```

Print what every thread is doing at this moment:

```bash
chronon dump --pid 12345
```

If the system refuses access to the process, see
[How to set up platform permissions](how-to.md#how-to-set-up-platform-permissions).


## What's in this section

<div class="chr-cards" markdown>

- **[Tutorial](tutorial.md)**

    Profile a small program, find its slowest function, and attach to a running
    process. Start here if you are new to Chronon.

- **[How-To Guides](how-to.md)**

    Recipes for specific goals: CPU use, GIL contention, slow imports, native code, JIT
    code, subprocesses, containers, core dumps, and more.

- **[Concepts](concepts.md)**

    How sampling works, what each mode and output format shows, and how to choose
    between them.

- **[CLI Reference](cli-reference.md)**

    Every option of `run`, `dump`, and `replay`, with defaults and examples.

- **[LLM Support](llm-support.md)**

    Give an agent `chronon-query` and its skill, and let it find hot frames,
    inspect call paths, and compare time ranges.

</div>

To profile and analyze from Python code, see the
**[Python API](../python-api/index.md)**. To learn how Chronon reads another process,
see **[How Chronon Works](../internals/index.md)**.
