---
description: "Capture, stream, and analyze profiles from Python scripts, tests, CI jobs, and notebooks."
---

<div class="chr-dawn chr-dawn--noon" markdown>

# Python API

</div>

Chronon's Python package captures and analyzes profiles from your own code. A
script can attach to a running process, collect samples, load a saved profile,
and work out where the time went. You can use it in scripts, test suites, CI
jobs, and Jupyter notebooks.

```python
import chronon
```

Functions such as `chronon.profile_process()` live in the top-level package.
Classes and enumerations live in `chronon.types`, for example
`chronon.types.Profiler`.


## What's in this section

<div class="chr-cards" markdown>

- **[Tutorial](tutorial.md)**

    Profile a small program, find its slowest lines, and watch it run live, all
    from one script. Start here if you are new to the API.

- **[How-To Guides](how-to.md)**

    Recipes for specific goals, such as finding slow lines, diagnosing GIL
    contention, taking snapshots, comparing profiles, and running in CI.

- **[Concepts](concepts.md)**

    How the API is designed, what samples and frames are, how self time differs
    from cumulative time, and what each capture mode keeps.

- **[API Reference](reference.md)**

    Every function, class, and enumeration, with signatures, defaults, and
    exceptions.

- **[Jupyter Integration](jupyter.md)**

    The `%%profile` cell magic, which shows a heatmap of your code below the
    cell.

</div>


## When to use the Python API {#why-use-the-python-api-instead-of-the-cli}

The CLI is the fastest path from "I wonder what is slow" to a flamegraph. The
Python API is for the cases where you want to act on the result in code:

- **Automated workflows**: Profile a subprocess in a test suite, CI pipeline, or
  benchmark, and assert on the result without shell commands.
- **Custom analysis**: Read every sample, line, and opcode, and build your own
  reports, comparisons, or regression checks.
- **Live monitoring**: Watch thread state while a process runs, to build a
  watchdog or feed a dashboard.
- **Notebooks**: Profile a cell and read the heatmap below it.


## The three layers of the API

The layers differ in who decides when to sample and where the samples go:

| Layer | Entry point | Samples go to | Use it to |
|-------|-------------|---------------|-----------|
| Batch | `profile_process()` | a file | investigate performance after the run |
| Streaming | `stream_process()` | your loop, as they arrive | monitor a process over time |
| Live | `types.Profiler` | your code, once per call | look at a process when you choose |

The following examples use `12345` as the process ID. Replace it with the ID of
a running Python process.

### Batch: profile now, analyze later

This example samples a process for 10 seconds and prints the five lines of
`my_module.py` that used the most CPU time:

```python
from collections import Counter

import chronon

# Attach, sample for 10 seconds, write a binary file
job = chronon.profile_process(
    pid=12345,
    output_path="profile.bin",
    duration_secs=10.0,
    mode=chronon.types.SamplingMode.CpuOnly,
)
result = job.wait(timeout=30.0)

# Load the file and add up the time per line
profile = chronon.read_profile("profile.bin")
interval_us = profile.sample_interval_us
line_times = Counter()
for sample in profile:
    if len(sample) == 0:
        continue
    leaf = sample[0]
    if "my_module.py" in leaf.file:
        line_times[leaf.line] += interval_us

for line, time_us in line_times.most_common(5):
    print(f"  line {line}: {time_us / 1000:.1f}ms self")
```

`profile_process()` samples in a background thread and returns a job as soon as
it has attached. `wait()` blocks until the capture ends. During a long capture,
`job.snapshot()` saves the samples collected so far while the job continues.

`read_profile()` loads the file, and you can then go through the same samples as
often as you like, each time with a different question.

To profile the program that is running the code, use
[`profile_self()`](reference.md#chronon.profile_self) in a `with` block.

### Streaming: observe threads in real time

This example prints what each thread is doing, 1,000 times per second for 5
seconds:

```python
import chronon

with chronon.stream_process(pid=12345, duration_secs=5.0) as records:
    for record in records:
        for thread in record.threads:
            top = thread.frames[0].function if thread.frames else "(idle)"
            print(f"Thread {thread.id}: {top}")
```

Each `SampleRecord` holds one sampling pass over the process: the call stack and
state flags of every thread at that moment. No file is involved.

### Live: single-shot sampling

This example looks at the process once:

```python
import chronon

profiler = chronon.types.Profiler(pid=12345)
threads = profiler.sample()

for thread in threads:
    top = thread.frames[0].function if thread.frames else "(idle)"
    print(f"Thread {thread.id}: {top}")
```

A `Profiler` attaches once and stays attached, and each call to `sample()` takes
one sampling pass. You decide when to call it: on a timer, when a request is
slow, or when a health check fails.


## Next steps

Follow the [Tutorial](tutorial.md) for a complete example with real output, or
read [Concepts](concepts.md#the-three-layer-api) for more on how to
choose a layer.
