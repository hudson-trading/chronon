---
title: "Tutorial: Profile a Python Program"
description: "Profile a small Python program, read its flamegraph, attach to a running process, and inspect it with a stack dump."
---

# Tutorial

In this tutorial you profile a small signal-processing program, read its
flamegraph, and find the function worth optimizing. Then you attach to a program
that is already running, separate its waiting from its computing, and look inside
it with a stack dump. You need no earlier experience with profilers.

!!! info "Prerequisites"

    This tutorial uses uv to set up CPython 3.14. Linux and macOS both restrict
    access to another process's memory. If Chronon reports a permission error, see
    [How to set up platform permissions](how-to.md#how-to-set-up-platform-permissions).


## Installation

[Install uv](https://docs.astral.sh/uv/getting-started/installation/), then create a
project for the tutorial. The example program uses NumPy, so add it as well:

```bash
uv init --bare --python 3.14 chronon-tutorial
cd chronon-tutorial
uv add chronon-profiler numpy
source .venv/bin/activate
```

Run the rest of the tutorial in this terminal, so that `chronon` and `python3` come
from the project. Check that the command works:

```bash
chronon --version
```

Chronon prints its version, such as `chronon 0.18.0`.

For prebuilt archives, Cargo, and source builds, see the
[installation guide](https://github.com/hudson-trading/chronon#installation).


## Your first profile

The program generates a noisy signal, smooths it, and computes its spectrum, three
times over. Save it as `first_profile.py` in the `chronon-tutorial` directory:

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

Put `chronon run --` in front of the command that you would normally type:

```bash
chronon run -- python3 first_profile.py
```

Chronon starts the script, takes snapshots of it until it exits, and writes the result:

```
● Running: python3 first_profile.py
● Attaching to process 2606418...
● Profiling (Ctrl-C to stop)...

● Collected 194 sample records in 2.0s
● Writing to profile.svg...
● Wrote profile to profile.svg
```

Each sample record is a snapshot of one thread's call stack: the function that
is executing, the function that called it, and so on up to the start of the
program. Chronon recorded 194 of them in 2.0 seconds, which matches the default
rate of 100 per second. Your process ID, sample count, and duration will differ.

If your sample count is close to zero, the program ended too soon. Give it more
work, for example with a larger `range` in the last lines.


## Reading the flamegraph

Open `profile.svg` in your browser. Each rectangle is a function, labeled with the
file and line that it was executing. It sits on top of the function that called it,
and its width is its share of the samples:

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/getting_started.svg"
          aria-label="Getting started flamegraph">
    <img src="../images/getting_started.svg" alt="Getting started flamegraph" />
  </object>
  <div class="caption">One run of the script. Hover over a rectangle to see its full name.</div>
</div>

Read the graph from the bottom up. `all` is the whole capture, and `<module>` is the
script itself. It calls `run_analysis`, which calls `generate_signal`, `smooth`, and
`compute_spectrum`. `run_analysis` has three rectangles because each source line gets
its own: lines 21, 22, and 23 make the three calls. The time of `run_analysis` is the
three widths together.

<figure class="chr-fig">
<svg viewBox="0 0 420 204" role="img" aria-labelledby="three-calls-title three-calls-desc">
  <title id="three-calls-title">Three calls in run_analysis give three rectangles</title>
  <desc id="three-calls-desc">Above, the calls of run_analysis: generate_signal in line 21, smooth in line 22, and compute_spectrum in line 23. A line joins each call to its own rectangle below, with 58, 87, and 42 samples. Together they are run_analysis, with 187 samples.</desc>
  <text class="t-mono t-accent t-start" x="160" y="18">21</text>
  <text class="t-mono t-start" x="184" y="18">generate_signal()</text>
  <text class="t-mono t-accent t-start" x="160" y="44">22</text>
  <text class="t-mono t-start" x="184" y="44">smooth(signal)</text>
  <text class="t-mono t-accent t-start" x="160" y="70">23</text>
  <text class="t-mono t-start" x="184" y="70">compute_spectrum(cleaned)</text>
  <path class="fig-line fig-line--accent" d="M152 14 H70 V108 M152 40 H142 V108 M385 66 H393 V108"/>
  <rect class="fig-box fig-box--accent" x="8" y="108" width="123.3" height="44" rx="3"/>
  <text class="t-mono" x="69.6" y="126">line 21</text>
  <text class="t-sm" x="69.6" y="143">58 samples</text>
  <rect class="fig-box fig-box--accent" x="133.3" y="108" width="186" height="44" rx="3"/>
  <text class="t-mono" x="226.3" y="126">line 22</text>
  <text class="t-sm" x="226.3" y="143">87 samples</text>
  <rect class="fig-box fig-box--accent" x="321.3" y="108" width="90.7" height="44" rx="3"/>
  <text class="t-mono" x="366.6" y="126">line 23</text>
  <text class="t-sm" x="366.6" y="143">42 samples</text>
  <path class="fig-line" d="M8 160 V168 H412 V160"/>
  <text x="210" y="192"><tspan class="t-mono">run_analysis</tspan>: 187 samples</text>
</svg>
<figcaption>Each line that makes a call gets its own rectangle. Add them up for the whole function.</figcaption>
</figure>

The narrow towers at the left are Python importing NumPy. Each rectangle includes the
time of everything above it.

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 420 268" role="img" aria-labelledby="read-flamegraph-title read-flamegraph-desc">
  <title id="read-flamegraph-title">How to read the flamegraph of first_profile.py</title>
  <desc id="read-flamegraph-desc">Climb from the bottom: all, module, then the widest run_analysis, smooth and convolve. convolve is the widest rectangle with nothing on top, but it is NumPy's code. The place to start is smooth below it, which is your code.</desc>
  <rect class="fig-box" x="9" y="234" width="402" height="30" rx="3"/>
  <text class="t-mono" x="210" y="253">all</text>
  <rect class="fig-box" x="23.58" y="188" width="387.42" height="42" rx="3"/>
  <text class="t-mono" x="217.29" y="206">&lt;module&gt;</text>
  <rect class="fig-box" x="23.58" y="142" width="118.8" height="42" rx="3"/>
  <rect class="fig-box" x="144.38" y="142" width="179.15" height="42" rx="3"/>
  <text class="t-mono" x="233.95" y="160">run_analysis</text>
  <rect class="fig-box" x="325.53" y="142" width="85.47" height="42" rx="3"/>
  <rect class="fig-box" x="34.01" y="96" width="108.37" height="42" rx="3"/>
  <rect class="fig-box" x="144.38" y="96" width="179.15" height="42" rx="3"/>
  <text class="t-mono" x="233.95" y="114">smooth</text>
  <rect class="fig-box" x="325.53" y="96" width="79.2" height="42" rx="3"/>
  <rect class="fig-box" x="144.38" y="50" width="179.15" height="42" rx="3"/>
  <text class="t-mono" x="233.95" y="68">convolve</text>
  <rect class="fig-box" x="325.53" y="50" width="79.2" height="42" rx="3"/>
  <rect class="fig-box" x="325.53" y="4" width="79.2" height="42" rx="3"/>
  <g class="fig-only-1">
    <rect class="fig-box fig-box--accent" x="23.58" y="188" width="387.42" height="42" rx="3"/>
  </g>
  <g class="fig-in-1">
    <text class="t-sm" x="217.29" y="222">your script</text>
  </g>
  <g class="fig-only-2">
    <rect class="fig-box fig-box--accent" x="144.38" y="142" width="179.15" height="42" rx="3"/>
    <rect class="fig-box fig-box--accent" x="144.38" y="96" width="179.15" height="42" rx="3"/>
  </g>
  <g class="fig-in-2">
    <text class="t-sm" x="233.95" y="176">follow the widest</text>
  </g>
  <g class="fig-in-3">
    <rect class="fig-box fig-box--accent" x="144.38" y="50" width="179.15" height="42" rx="3"/>
    <text class="t-sm" x="233.95" y="84">NumPy's code</text>
    <text x="233.95" y="36">widest, nothing on top</text>
  </g>
  <g class="fig-in-4">
    <rect class="fig-ring" x="145.38" y="97" width="177.15" height="40" rx="2"/>
    <text class="t-accent" x="233.95" y="130">your code: start here</text>
  </g>
</svg>
<figcaption>Go up to the widest rectangle with nothing on top. Then start with your own function below it.</figcaption>
</figure>

Now look for the widest rectangle with nothing on top. Here it is `convolve`, which
belongs to NumPy and has 45% of the samples. To make this program faster, start with
your own function that calls it, `smooth`. On your machine another function, such as
`generate_signal`, may come first.

The graph is interactive, both here and in your browser:

- **Hover** over a rectangle to see its function, file, line number, and sample count.
- **Click** a rectangle to zoom into it. **Reset Zoom** at the top left takes you back.
- **Search** for a function by name with Ctrl+F.

For more on what the shapes mean, see
[Concepts: Flamegraphs](concepts.md#flamegraphs).


## Trying CPU mode

A function can take a long time because it computes or because it waits. By
default, Chronon uses **wall-clock mode**, which records every sample and so shows
both. **CPU mode** keeps only the samples in which the thread was using the CPU:

```bash
chronon run --mode cpu -o cpu.svg -- python3 first_profile.py
```

The `-o` option names the output file, so `profile.svg` from the first run is still
there. Open both. They look much alike, because this script computes from start to
end and never waits.

That is the mark of a function that computes: it is wide in both graphs. In
the next section you profile a program for which the two modes disagree.


## Attaching to a running process

Often the program that you want to profile is already running: a web server, a
training loop, or a Jupyter kernel. Chronon can attach to it without a restart.

To try this, make a program that does not stop. It repeats the same analysis and
sleeps for a second after each one. Save it as `long_running.py` next to
`first_profile.py`:

```python
# long_running.py
import os
import time

from first_profile import run_analysis

print(f"PID {os.getpid()}", flush=True)
while True:
    run_analysis()
    time.sleep(1)
```

Open a second terminal in the same directory and start it there. It prints its
process ID (PID) and runs until you stop it:

```bash
source .venv/bin/activate
python3 long_running.py
```

Back in the first terminal, attach to that process for 10 seconds. Replace `12345`
with the PID that the script printed:

```bash
chronon run --pid 12345 --duration 10 -o attached.svg
```

The script does not notice. By default, Chronon reads the stacks from the
process's memory and does not stop its threads.

!!! tip "If Chronon cannot attach"

    Many Linux systems let a program inspect only the processes that it started, so
    `chronon run -- ...` works and `--pid` is refused. See
    [How to set up platform permissions](how-to.md#how-to-set-up-platform-permissions).

Open `attached.svg`. Beside the familiar functions there is a new `<module>` rectangle
for line 10 of `long_running.py`, the `time.sleep(1)`, with nothing on top of it. In
our capture it held 61% of the samples: one analysis takes about 0.6 seconds, and the
sleep one second.

Now capture the same process in CPU mode:

```bash
chronon run --pid 12345 --mode cpu --duration 10 -o attached_cpu.svg
```

The sleep is gone from `attached_cpu.svg`, and `run_analysis` fills its whole width. A
function that is wide in wall-clock mode and missing in CPU mode is waiting: for I/O,
for a lock, or, as here, for a timer. A faster algorithm will not help it. See
[Concepts: Profiling modes and thread
state](concepts.md#profiling-modes-and-thread-state) for the other modes.

<figure class="chr-fig">
<svg viewBox="0 0 360 194" role="img" aria-labelledby="wall-and-cpu-title wall-and-cpu-desc">
  <title id="wall-and-cpu-title">The attached program in wall mode and in CPU mode</title>
  <desc id="wall-and-cpu-desc">In wall mode, line 10 of the module, which sleeps, has 61% of the width and run_analysis 39%. In CPU mode, the sleep is gone and run_analysis fills the whole width.</desc>
  <text class="t-title t-start" x="10" y="16">WALL MODE</text>
  <rect class="fig-box" x="10" y="26" width="205.2" height="38" rx="3"/>
  <text class="t-mono" x="112.6" y="49">&lt;module&gt;, line 10</text>
  <rect class="fig-box fig-box--accent" x="217.2" y="26" width="132.8" height="38" rx="3"/>
  <text class="t-mono" x="283.6" y="49">run_analysis</text>
  <path class="fig-fill" d="M217.2 68 H350 V122 H10Z"/>
  <text class="t-sm" x="112.6" y="81">sleeps</text>
  <text class="t-accent" x="283.6" y="100">computes</text>
  <text class="t-title t-start" x="10" y="142">CPU MODE</text>
  <rect class="fig-box fig-box--accent" x="10" y="152" width="340" height="38" rx="3"/>
  <text class="t-mono" x="180" y="175">run_analysis</text>
</svg>
<figcaption>CPU mode leaves out the sleep, so <code>run_analysis</code> gets the whole width.</figcaption>
</figure>

You can press Ctrl+C at any time to stop a capture early. Chronon writes the
samples that it has collected so far. Without `--duration`, that is the normal way
to end a capture of a running process.


## Stack dumps

A profile shows where time goes over many samples. When a program seems stuck, one
question matters more: what is it doing right now? `chronon dump` answers it
in the terminal. Leave `long_running.py` running and dump it:

```bash
chronon dump --pid 12345
```

Chronon prints the call stack of every thread. Each function call on the stack is a
**frame**, shown with its file, line, column, and source code:

```
● Stack dump for PID 2758916
  Command line: python3 long_running.py

  Interpreter #0

    ◎ Thread 2758916 CPU
      Frame 0  generate_signal @ /home/me/demo/first_profile.py:8:36
          >  8 |     return np.sin(2 * np.pi * t) + rng.standard_normal(n) * 0.5

      Frame 1  run_analysis @ /home/me/demo/first_profile.py:21:14
          > 21 |     signal = generate_signal()

      Frame 2  <module> @ /home/me/demo/long_running.py:9:5
          >  9 |     run_analysis()
```

Frame 0 is the function that was executing, and each frame after it is the caller
of the one before. The `CPU` badge beside the thread shows that it was running. If
yours shows only `<module>` and an `IDLE` badge, you caught the script asleep. Run the
command a few more times to catch it in one of its three functions.

Several badges refer to the global interpreter lock (GIL), which lets one thread at a
time run Python code. This thread has no `GIL` badge because NumPy releases the lock
during long computations. The [CLI Reference](cli-reference.md#output) explains every
badge.

Add `--locals` to see the values that each function is working with:

```bash
chronon dump --pid 12345 --locals
```

Each function now lists its arguments and local variables, and `<module>` its global
variables. This is the frame of `smooth`:

```
      Frame 1  smooth @ /home/me/demo/first_profile.py:13:12
          > 13 |     return np.convolve(signal, kernel, mode="same")

             Arguments: (signal: <numpy.ndarray at 0x789eae362c10>, window: 500)

             Locals:
               kernel: <numpy.ndarray at 0x789eae30e910>
```

When you have seen enough, press Ctrl+C in the second terminal to stop the script.


## Choosing an output format

A flamegraph adds up the whole run, so it cannot show what happened first and what
came later. Other formats keep the order of events. Choose one with `--format`:

```bash
# Firefox Profiler (timeline, call tree, markers)
chronon run --format gecko -o profile.gecko.json -- python3 first_profile.py

# Speedscope (time-ordered and left-heavy views)
chronon run --format speedscope -o profile.speedscope.json \
    -- python3 first_profile.py

# Compact binary (convert it later with chronon replay)
chronon run --format binary -o profile.bin -- python3 first_profile.py
```

<figure class="chr-fig">
<svg viewBox="0 0 420 184" role="img" aria-labelledby="time-order-title time-order-desc">
  <title id="time-order-title">The same samples in time order and added up</title>
  <desc id="time-order-desc">Above, a run in time order, without the imports: generate_signal, smooth and compute_spectrum, three times. The three smooth blocks have 33, 27 and 28 samples. Below, the flamegraph of the same run, with one smooth block of 88 samples.</desc>
  <text class="t-title t-start" x="14" y="16">IN ORDER</text>
  <rect class="fig-box" x="15" y="28" width="40.27" height="40" rx="3"/>
  <rect class="fig-box fig-box--accent" x="57.27" y="28" width="61.41" height="40" rx="3"/>
  <text class="t-sm" x="87.97" y="52">smooth</text>
  <path class="fig-fill" d="M57.27 72 H118.68 L201.31 132 H139.9Z"/>
  <rect class="fig-box" x="120.69" y="28" width="28.75" height="40" rx="3"/>
  <rect class="fig-box" x="151.43" y="28" width="38.35" height="40" rx="3"/>
  <rect class="fig-box fig-box--accent" x="191.78" y="28" width="49.88" height="40" rx="3"/>
  <text class="t-sm" x="216.72" y="52">smooth</text>
  <path class="fig-fill" d="M191.78 72 H241.66 L253.19 132 H203.31Z"/>
  <rect class="fig-box" x="243.67" y="28" width="26.82" height="40" rx="3"/>
  <rect class="fig-box" x="272.49" y="28" width="40.27" height="40" rx="3"/>
  <rect class="fig-box fig-box--accent" x="314.76" y="28" width="51.8" height="40" rx="3"/>
  <text class="t-sm" x="340.66" y="52">smooth</text>
  <path class="fig-fill" d="M314.76 72 H366.56 L306.99 132 H255.19Z"/>
  <rect class="fig-box" x="368.57" y="28" width="36.43" height="40" rx="3"/>
  <text class="t-title t-start" x="14" y="124">ADDED UP</text>
  <rect class="fig-box" x="15" y="136" width="122.9" height="40" rx="3"/>
  <text class="t-sm" x="76.45" y="160">generate_signal</text>
  <rect class="fig-box fig-box--accent" x="139.9" y="136" width="167.1" height="40" rx="3"/>
  <text x="223.45" y="160.5">smooth</text>
  <rect class="fig-box" x="309" y="136" width="96" height="40" rx="3"/>
  <text class="t-sm" x="357" y="160">compute_..</text>
</svg>
<figcaption>The flamegraph adds up the three calls of <code>smooth</code>, so it no longer shows when they ran.</figcaption>
</figure>

Open the first file at [Firefox Profiler](https://profiler.firefox.com/) and the
second at [Speedscope](https://www.speedscope.app/). The binary file is for
Chronon itself. It lets you capture once and decide on a format later:

```bash
chronon replay profile.bin --format speedscope -o replayed.speedscope.json
```

For help with the choice, see
[Concepts: Output formats](concepts.md#output-formats).


## Next steps

- **[How-To Guides](how-to.md)**: recipes for specific goals, such as finding
  slow imports, following Python calls into C code, or profiling worker processes.
- **[Concepts](concepts.md)**: what the modes, graphs, and formats mean, and how
  to choose between them.
- **[CLI Reference](cli-reference.md)**: every command and option.
- **[Python API](../python-api/index.md)**: profiling and analysis from Python code.
