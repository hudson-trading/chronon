---
title: "Python API Tutorial"
description: "Profile a program from a Python script, find its slowest lines, measure CPU use, and watch it run live."
---

# Python API Tutorial

In this tutorial, you profile a small program from Python and find the two lines
where faster code would help. You then measure how much of its time it spends on
the CPU, and watch it run live. All of it fits in one short script.

!!! tip "Prerequisites"

    This tutorial uses uv to set up CPython 3.14. If a step fails with
    `PermissionError`, see
    [Platform permissions](../guide/how-to.md#how-to-set-up-platform-permissions).

[Install uv](https://docs.astral.sh/uv/getting-started/installation/), then create a
project for the tutorial. Save both scripts in the `chronon-api` directory:

```bash
uv init --bare --python 3.14 chronon-api
cd chronon-api
uv add chronon-profiler
```

If there is no package for your platform, or you want an unreleased version,
[build Chronon from source](https://github.com/hudson-trading/chronon#build-from-source).


## Create a target program

You need something to profile. Create a file called `target.py`:

```python
# target.py
"""A small workload that mixes C extension work and pure Python."""
import time
import hashlib


def compute_hashes(n=500_000):
    """Hash strings in a loop; pure Python + C extension."""
    results = []
    for i in range(n):
        results.append(hashlib.sha256(str(i).encode()).hexdigest())
    return results


def sort_results(results):
    """Sort the hash strings with the built-in sort."""
    return sorted(results)


def simulate_io():
    """Pretend to wait for a network response."""
    time.sleep(0.5)


def main():
    simulate_io()
    results = compute_hashes()
    sorted_results = sort_results(results)
    print(f"Processed {len(sorted_results)} items")


if __name__ == "__main__":
    main()
```

The script mixes three kinds of work on purpose:

- **I/O wait**: `simulate_io()` sleeps to simulate a network call.
- **C extension work**: `hashlib.sha256` computes each hash in C.
- **Interpreter work**: the `for` loop runs Python bytecode, and the built-in
  `sorted()` compares the strings. Both hold the GIL.

Run it once to verify:

```bash
uv run python target.py
```

```
Processed 500000 items
```


## Profile it from Python

Create a second file called `analyze.py`:

```python
# analyze.py
"""Profile target.py and print where time goes."""
import subprocess
import sys
import time
import chronon

# 1. Launch the target
proc = subprocess.Popen([sys.executable, "target.py"])
time.sleep(0.1)  # let the interpreter initialize

# 2. Profile it
job = chronon.profile_process(
    proc.pid,
    "profile.bin",
    duration_secs=30.0,  # stops when the process exits
    sample_interval_us=1_000,
)
result = job.wait(timeout=60.0)
proc.wait()
print(f"Collected {result.sample_count} samples in {result.duration_secs:.1f}s")
```

Run it:

```bash
uv run python analyze.py
```

```
Processed 500000 items
Collected 650 samples in 0.7s
```

The number of samples, the times, and the thread IDs on this page will differ
on your machine.

Chronon took 650 samples in 0.7 seconds, close to the 1,000 per second that
`sample_interval_us=1_000` asks for. The capture ended early because the target
exited.

`profile_process()` samples in a background thread, so your script is free to do
other work until it calls `job.wait()`. The target keeps running at its normal
pace, because the default capture does not suspend its threads.


## Load the profile

The samples are now in `profile.bin`. Add this step to `analyze.py` to load them,
and run the script again. Do the same for each step that follows.

```python
# 3. Load and inspect
profile = chronon.read_profile("profile.bin")
interval_us = profile.sample_interval_us
assert interval_us is not None

print(f"Python version: {'.'.join(map(str, profile.python_version))}")
print(f"Samples:        {profile.sample_count}")
print(f"Interval:       {interval_us}us")
```

```
Python version: 3.14.6
Samples:        650
Interval:       1000us
```

The `Profile` object holds every sample of the capture, together with facts about
the target. Chronon read the Python version from the target's memory.


## Iterate over samples and frames

Loop over the `Profile` to get `Sample` objects. Each one is a single thread's
stack and state at one moment, and you can loop over it in turn to get its
`Frame` objects:

```python
# 4. Peek at the first non-empty sample
for sample in profile:
    if len(sample) == 0:
        continue
    print(f"Thread {sample.thread_id} at t={sample.timestamp_us}us")
    print(f"  GIL: {sample.has_gil}")
    print(f"  Stack ({len(sample)} frames):")
    for frame in sample:
        print(f"    {frame.function} @ {frame.file}:{frame.line}")
    break
```

```
Thread 2265526 at t=1798248937973884us
  GIL: False
  Stack (3 frames):
    simulate_io @ /path/to/target.py:22
    main @ /path/to/target.py:26
    <module> @ /path/to/target.py:33
```

Read the stack from the top. The innermost frame, or leaf, comes first, so
`sample[0]` is the function that was running, and the last frame is the entry
point. This sample caught the target in the `time.sleep()` call on line 22. The
thread did not hold the GIL, because `sleep()` releases it.

`has_gil` is one of several flags that describe what the thread was doing. The
[`Sample` reference](reference.md#chronon.types.Sample) lists the others.


## Find where time goes

One sample says little, but many of them make an estimate: if the thread holds the
GIL in half of the samples, it held the GIL for about half of the time.
Count the samples that held the GIL and those taken during garbage collection:

```python
# 5. Runtime breakdown for target.py
total = profile.sample_count or 1
gil_held = sum(1 for s in profile if s.has_gil)
in_gc = sum(1 for s in profile if s.in_gc)

print(f"\nRuntime breakdown ({total} samples):")
print(f"  GIL held:  {gil_held / total * 100:.0f}%")
print(f"  In GC:     {in_gc / total * 100:.0f}%")
```

```
Runtime breakdown (650 samples):
  GIL held:  41%
  In GC:     0%
```

The thread held the GIL for about 41% of the time. Garbage collection does not
show up at all.

Now find out which lines took the time. Each sample stands for one interval, so
add one interval to the line in the leaf frame:

```python
# 6. Hottest lines by self time
from collections import Counter

line_times = Counter()
for sample in profile:
    if len(sample) == 0:
        continue
    leaf = sample[0]
    if "target.py" in leaf.file:
        line_times[leaf.line] += interval_us

print("\nHottest lines (self time):")
total_us = interval_us * total
for line, time_us in line_times.most_common(5):
    pct = time_us / total_us * 100
    print(f"  line {line:3d}: {time_us / 1000:7.1f}ms  ({pct:.1f}%)")
```

```
Hottest lines (self time):
  line  22:   384.0ms  (59.1%)
  line  17:   131.0ms  (20.2%)
  line  11:   119.0ms  (18.3%)
  line  33:    11.0ms  (1.7%)
  line  10:     3.0ms  (0.5%)
```

This is **[self time](concepts.md#cumulative-time-vs-self-time)**: the time spent
in a line itself, without the Python functions that it calls. The sleep on line
22 comes first, because the default capture measures elapsed time, and waiting
counts. To rank only the lines that did work, skip the samples without the GIL:

```python
# 7. Hottest lines while holding the GIL
gil_times = Counter()
for sample in profile:
    if len(sample) == 0 or not sample.has_gil:
        continue
    leaf = sample[0]
    if "target.py" in leaf.file:
        gil_times[leaf.line] += interval_us

print("\nHottest lines (GIL held):")
for line, time_us in gil_times.most_common(2):
    print(f"  line {line:3d}: {time_us / 1000:7.1f}ms")
```

```
Hottest lines (GIL held):
  line  17:   131.0ms
  line  11:   119.0ms
```

<figure class="chr-fig">
<svg viewBox="0 0 420 132" role="img" aria-labelledby="target-run-title target-run-desc">
  <title id="target-run-title">The run of target.py in samples</title>
  <desc id="target-run-desc">Time goes from left to right. The thread sleeps on line 22 for 384 ms without the GIL, then hashes on line 11 for 119 ms and sorts on line 17 for 131 ms while it holds the GIL. One mark stands for ten samples.</desc>
  <rect class="fig-box" x="4" y="4" width="244" height="62" rx="3"/>
  <text x="126" y="25">line 22</text>
  <text class="t-sm" x="126" y="42">sleep</text>
  <text class="t-sm" x="126" y="58">384 ms</text>
  <path class="fig-tick fig-tick--off" d="M5.75 80 V104 M12.25 80 V104 M18.75 80 V104 M25.25 80 V104 M31.75 80 V104 M38.25 80 V104 M44.75 80 V104 M51.25 80 V104 M57.75 80 V104 M64.25 80 V104 M70.75 80 V104 M77.25 80 V104 M83.75 80 V104 M90.25 80 V104 M96.75 80 V104 M103.25 80 V104 M109.75 80 V104 M116.25 80 V104 M122.75 80 V104 M129.25 80 V104 M135.75 80 V104 M142.25 80 V104 M148.75 80 V104 M155.25 80 V104 M161.75 80 V104 M168.25 80 V104 M174.75 80 V104 M181.25 80 V104 M187.75 80 V104 M194.25 80 V104 M200.75 80 V104 M207.25 80 V104 M213.75 80 V104 M220.25 80 V104 M226.75 80 V104 M233.25 80 V104 M239.75 80 V104 M246.25 80 V104"/>
  <rect class="fig-box" x="251" y="4" width="75" height="62" rx="3"/>
  <text x="288.5" y="25">line 11</text>
  <text class="t-sm" x="288.5" y="42">hash</text>
  <text class="t-sm" x="288.5" y="58">119 ms</text>
  <path class="fig-tick fig-tick--on" d="M252.75 80 V104 M259.25 80 V104 M265.75 80 V104 M272.25 80 V104 M278.75 80 V104 M285.25 80 V104 M291.75 80 V104 M298.25 80 V104 M304.75 80 V104 M311.25 80 V104 M317.75 80 V104 M324.25 80 V104"/>
  <rect class="fig-box" x="329" y="4" width="81.5" height="62" rx="3"/>
  <text x="369.8" y="25">line 17</text>
  <text class="t-sm" x="369.8" y="42">sort</text>
  <text class="t-sm" x="369.8" y="58">131 ms</text>
  <path class="fig-tick fig-tick--on" d="M330.75 80 V104 M337.25 80 V104 M343.75 80 V104 M350.25 80 V104 M356.75 80 V104 M363.25 80 V104 M369.75 80 V104 M376.25 80 V104 M382.75 80 V104 M389.25 80 V104 M395.75 80 V104 M402.25 80 V104 M408.75 80 V104"/>
  <text class="t-sm" x="126" y="126">no GIL</text>
  <text class="t-accent" x="330.8" y="126">GIL held</text>
</svg>
<figcaption>The run from left to right, one mark for ten samples. Only the gold ones are left in the second list.</figcaption>
</figure>

The two lines that held the GIL are where faster code would help.


## Collect CPU state

Holding the GIL is not the same as using the CPU: a C extension can release the
GIL and still compute. The default capture does not record CPU state, but the
CLI's `--mode all` does. This step runs the target under the CLI and reads the
result from Python:

```python
# 8. Capture CPU state
subprocess.run(
    [
        "chronon", "run", "--mode", "all", "--format", "binary",
        "-o", "state.bin", "--", sys.executable, "target.py",
    ],
    check=True,
)
state_profile = chronon.read_profile("state.bin")
if state_profile.sample_count:
    on_cpu = sum(s.on_cpu for s in state_profile)
    print(f"On CPU: {on_cpu / state_profile.sample_count * 100:.0f}% of samples")
else:
    print("No samples collected")
```

The CLI prints its own progress messages. The last line comes from the script:

```
On CPU: 40% of samples
```

The target was on the CPU for about 40% of the time, close to the 41% with the
GIL. This program computes only while it holds the GIL, and it spends the rest
of its time asleep.

This step reads only the flags. Files from the CLI store their stacks in the
opposite order, so `sample[0]` is not the leaf there. See
[Frames and their ordering](concepts.md#frames-and-their-ordering).

Do not use `SamplingMode.CpuOnly` for this measurement. It keeps only the samples
on the CPU, so the result would always be 100%. See
[CPU and I/O analysis](how-to.md#how-to-understand-whether-your-code-is-cpu-bound-or-io-bound)
for other combinations.


## Stream live data (no file needed)

So far, you analyzed the program after it had finished. `stream_process()` shows
you what it does while it runs, without a file:

```python
# 9. Live streaming
proc = subprocess.Popen([sys.executable, "target.py"])
time.sleep(0.1)

with chronon.stream_process(
    proc.pid,
    sample_interval_us=5_000,
    duration_secs=1.0,
) as records:
    for record in records:
        for thread in record.threads:
            top = thread.frames[0].function if thread.frames else "(idle)"
            gil = "GIL" if thread.has_gil else "---"
            print(f"  t={record.timestamp_us}  thread={thread.id}  "
                  f"{gil}  {top}")

proc.wait()
```

```
  t=1798248940017102  thread=2265621  ---  simulate_io
  t=1798248940022220  thread=2265621  ---  simulate_io
  t=1798248940027363  thread=2265621  GIL  compute_hashes
  t=1798248940032495  thread=2265621  GIL  compute_hashes
```

This excerpt catches the moment when the thread wakes up, takes the GIL, and
starts to compute the hashes. The timestamps are in microseconds, so the lines
are about 5 milliseconds apart, as `sample_interval_us=5_000` asks for.

Each pass through the outer loop receives one `SampleRecord`, which holds a
snapshot of every thread at that moment. The stream ends when the duration
expires or the target exits.


## What's next

- **[How-To Guides](how-to.md)**: Recipes for snapshots, GIL analysis, profile
  comparisons, stack export, native capture, and CI.
- **[Concepts](concepts.md)**: How the API is designed, and how self time differs
  from cumulative time.
- **[Profiling Modes](../guide/concepts.md#profiling-modes-and-thread-state)**:
  When to use wall, CPU, GIL, and exception modes.
- **[Jupyter Integration](jupyter.md)**: Profile a notebook cell and see the
  heatmap below it.
- **[API Reference](reference.md)**: Every function, class, and enumeration.
