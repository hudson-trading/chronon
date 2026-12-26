# Tutorial

A practical introduction to Chronon.
Install Chronon and capture your first profile.
Then read the flamegraph, try CPU mode, attach to a process, and inspect a stack dump.
Start here if you are new to Chronon.

!!! info "Prerequisites"

    This tutorial uses uv to set up CPython 3.14.
    On Linux, ensure you have ptrace permissions. See
    [How to set up platform permissions](how-to.md#how-to-set-up-platform-permissions).


## Installation

[Install uv](https://docs.astral.sh/uv/getting-started/installation/), then
create a project for the tutorial. The example uses NumPy to process a signal.

```bash
uv init --bare --python 3.14 chronon-tutorial
cd chronon-tutorial
uv add chronon-profiler numpy
source .venv/bin/activate
chronon --help
```

Run the remaining commands in the same terminal so that `chronon` and
`python3` use the project environment.

For prebuilt archives, Cargo, and source builds, see the
[installation guide](https://github.com/hudson-trading/chronon#installation).
To read binary profiles as JSON, see [chronon-query](llm-support.md).


## Your first profile

Save this program as `first_profile.py` in the `chronon-tutorial` directory.

```python
# first_profile.py
import numpy as np

def generate_signal(n=10_000_000):
    """Create a noisy composite signal."""
    rng = np.random.default_rng(42)
    t = np.linspace(0, 100, n)
    return np.sin(2 * np.pi * t) + rng.standard_normal(n) * 0.5

def smooth(signal, window=500):
    """Moving-average filter via convolution."""
    kernel = np.ones(window) / window
    return np.convolve(signal, kernel, mode="same")

def compute_spectrum(signal):
    """FFT power spectrum."""
    fft = np.fft.rfft(signal)
    return np.abs(fft) ** 2

def run_analysis():
    signal = generate_signal()
    cleaned = smooth(signal)
    spectrum = compute_spectrum(cleaned)
    return spectrum

if __name__ == "__main__":
    for _ in range(3):
        run_analysis()
```

Profile it:

=== "Launch a command (most common)"

    ```bash
    chronon run -- python3 first_profile.py
    ```

=== "Attach to an existing process"

    ```bash
    chronon run --pid 12345 --duration 30
    ```

This capture does not need code changes or decorators.

Chronon launches the script, attaches to it, and begins sampling:

```
● Running: python3 first_profile.py
● Attaching to process 97543...
● Profiling (Ctrl-C to stop)...

● Collected 150 sample records in 1.5s
● Writing to profile.svg...
● Wrote profile to profile.svg
```

The output tells you:

- **150 sample records** describe snapshots of the call stack.
- The result is an SVG flamegraph.

Sample counts and duration depend on your machine and workload.

Pass `--show-stats` for detailed capture statistics.
The output reports sample attempts, failures, failure percentage, and error categories.

!!! tip "Fast sanity check"

    A successful first run shows attach/start messages, a non-zero
    sample count, and a written output file.
    If sample count is near zero, increase runtime or profile during active work.


## Reading the flamegraph

Open the SVG in your browser. You will see nested rectangles that represent
the call stack, with width proportional to the number of samples:

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/getting_started.svg"
          aria-label="Getting started flamegraph">
    <img src="../images/getting_started.svg" alt="Getting started flamegraph" />
  </object>
  <div class="caption">Getting started - hover to inspect, click to zoom, Ctrl+F to search</div>
</div>

In this example, `generate_signal`, `smooth`, and `compute_spectrum`
each account for a significant share of samples. The width of a rectangle
tells you how much time that function consumed (directly or through functions
it called).

You can:

- **Hover** over a rectangle to see function name, file, line number, and
  sample count.
- **Click** to zoom into that subtree.
- **Search** for a function by name.

For a deeper explanation of flamegraph anatomy, see
[Concepts: Flamegraphs](concepts.md#flamegraphs).


## Trying CPU mode

By default Chronon uses **wall-clock mode**, which records every sample
regardless of thread state. To focus on CPU hotspots only, use CPU mode:

```bash
chronon run --mode cpu -- python3 first_profile.py
```

Wall mode shows where elapsed time goes (such as I/O waits and sleeps).
CPU mode shows where CPU cycles are actually consumed, with all idle time
filtered out.

If a function is prominent in both wall and CPU profiles, it is a true
computational hotspot. If it is prominent in wall but absent from CPU, it is
I/O-bound. See [Concepts: Profiling modes and thread state](concepts.md#profiling-modes-and-thread-state)
for the full picture.


## Attaching to a running process

Attach by PID to a Python process that is already active.
Examples include an ETL job, a Jupyter kernel, or a training loop:

```bash
chronon run --pid 12345 --duration 30
```

Chronon collects samples for 30 seconds, then writes a flamegraph.
The default Python capture does not suspend target threads.
Native capture and `--blocking` suspend target threads during capture.
Profiler overhead depends on the capture options and sample rate.

Press Ctrl+C at any time to stop early. Chronon will finalize the output
with the samples collected so far.

## Stack dumps

For a quick snapshot of a process's current activity, use `dump`:

!!! info "When to use `run` vs `dump`"

    Use `run` when you need statistical hotspots over time and output files.
    Use `dump` when you need an immediate backtrace of current thread state.

```bash
chronon dump --pid 12345
```

This prints the full call stack of every thread with status badges and
source context:

```
● Stack dump for PID 97626

  Interpreter #0

    ◎ Thread 97626 IDLE
      ├   0 smooth → first_profile.py:50
      ╰   1 <module> → first_profile.py:65
```

The status badges show each thread's current activity:

| Badge | Meaning |
|-------|---------|
| **GIL** | Thread holds the global interpreter lock |
| **CPU** | OS state indicates CPU activity |
| **WAIT** | Thread waits to acquire the GIL |
| **ERR** | Thread has an active exception |
| **IDLE** | None of the above (sleeping, waiting on I/O, etc.) |

`dump` is the fastest way to diagnose a stuck or slow process. The dump prints the current stacks in the terminal.

!!! tip "Use `--locals` to see local variables in dumps"

    By default, Chronon only shows function names and source lines.
    Pass `--locals` to include local variable names and values in each frame.


## Choosing an output format

By default Chronon writes an SVG flamegraph. You can choose a different
format with `--format`:

```bash
# Firefox Profiler (timeline, call tree, markers)
chronon run --pid 12345 --format gecko -o profile.gecko.json

# Speedscope (time-ordered and left-heavy views)
chronon run --pid 12345 --format speedscope -o profile.speedscope.json

# Compact binary (fastest capture, replay later)
chronon run --pid 12345 --format binary -o profile.bin

# Write a local flamegraph and stream the same samples to Pyroscope
chronon run --pid 12345 --format flamegraph --format pyroscope -o profile.svg
```

See [How-To Guides](how-to.md#how-to-output-to-firefox-profiler) for
step-by-step instructions on each format, or
[Concepts: Output formats](concepts.md#output-formats) for when to choose
each one.


## Next steps

- **[How-To Guides](how-to.md)**: task-oriented recipes for specific goals,
  such as runtime control channels for long-running sessions.
- **[Concepts](concepts.md)**: explanations of profiling modes,
  flamegraphs, native stacks, control channels, and more.
- **[CLI Reference](cli-reference.md)**: complete command and option reference.
- **[Python API](../python-api/index.md)**: programmatic profiling and
  analysis from Python code.
