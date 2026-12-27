---
description: "Profile a Jupyter notebook cell with %%profile and read the line-by-line heatmap that appears below it."
---

# Jupyter Integration

Put `%%profile` on the first line of a notebook cell, and Chronon runs the cell
and shows a heatmap of its code below it: each line with the time it took and a
color from white to red. This page covers setup, the options of the magic,
how to read the heatmap, and how to save a profile for later.


## Setup and installation

In your [uv project](../guide/tutorial.md#installation), install Chronon with the
`jupyter` extra, and start JupyterLab from the same environment. Run these commands in
a terminal:

```bash
uv add "chronon-profiler[jupyter]" jupyterlab
uv run jupyter lab
```

Select the project's Python kernel. If you already run JupyterLab elsewhere,
run `uv add "chronon-profiler[jupyter]"` in the kernel's project and restart
the kernel.

For an unreleased checkout, use the
[source build instructions](https://github.com/hudson-trading/chronon#build-from-source).

Then load the extension:

```python
%load_ext chronon
```

You can now use the `%%profile` cell magic. If you restart the kernel, load the
extension again.

!!! note "Permissions"

    The magic profiles its own kernel process, which Linux allows without extra
    permissions. On macOS, or for permission errors, see
    [Platform permissions](../guide/how-to.md#how-to-set-up-platform-permissions).


## Your first `%%profile`

Run this cell, which hashes 200,000 numbers:

```python
%%profile
import hashlib

def compute(n=200_000):
    for i in range(n):
        hashlib.sha256(str(i).encode()).hexdigest()

compute()
```

The heatmap appears below the cell:

<figure class="chr-fig">
<svg viewBox="0 0 420 284" role="img" aria-labelledby="heatmap-title heatmap-desc">
  <title id="heatmap-title">The heatmap of the hashing cell</title>
  <desc id="heatmap-desc">The seven lines of the cell in the cumulative view. Line 4, the loop, has 1.5% and 2.8 ms on pale yellow. Line 5, the hash, has 48.5% and 88.4 ms on red-orange. Line 7, the call to compute(), has 50.0% and 91.2 ms on red. The other lines have no samples.</desc>
  <rect class="heat-card" x="4" y="4" width="412" height="276" rx="8"/>
  <text class="heat-ink heat-strong t-start" x="16" y="29">Cumulative</text>
  <text class="heat-ink heat-soft t-start" x="108" y="29">Self</text>
  <path class="heat-tab" d="M16 38 H90"/>
  <text class="t-mono heat-ink heat-soft t-end" x="18" y="60">1</text>
  <text class="t-mono heat-ink t-start" x="81" y="60">import hashlib</text>
  <text class="t-mono heat-ink heat-soft t-end" x="18" y="84">2</text>
  <text class="t-mono heat-ink heat-soft t-end" x="18" y="108">3</text>
  <text class="t-mono heat-ink t-start" x="81" y="108">def compute(n=200_000):</text>
  <rect class="heat-1" x="4" y="116" width="412" height="44"/>
  <text class="t-mono heat-ink heat-soft t-end" x="18" y="142">4</text>
  <text class="heat-ink heat-strong t-end" x="69" y="135">1.5%</text>
  <text class="heat-ink heat-time t-end" x="69" y="151">2.8ms</text>
  <text class="t-mono heat-ink t-start" x="89" y="142">for i in range(n):</text>
  <rect class="heat-4" x="4" y="160" width="412" height="44"/>
  <text class="t-mono heat-ink t-end" x="18" y="186">5</text>
  <text class="heat-ink heat-strong t-end" x="69" y="179">48.5%</text>
  <text class="heat-ink heat-time t-end" x="69" y="195">88.4ms</text>
  <text class="t-mono heat-ink t-start" x="97" y="186">hashlib.sha256(str(i).encode()).hexdigest()</text>
  <text class="t-mono heat-ink heat-soft t-end" x="18" y="220">6</text>
  <rect class="heat-5" x="4" y="228" width="412" height="44"/>
  <text class="t-mono heat-ink t-end" x="18" y="254">7</text>
  <text class="heat-ink heat-strong t-end" x="69" y="247">50.0%</text>
  <text class="heat-ink heat-time t-end" x="69" y="263">91.2ms</text>
  <text class="t-mono heat-ink t-start" x="81" y="254">compute()</text>
</svg>
<figcaption>The heatmap of this cell, simplified. The redder the line, the more time it took.</figcaption>
</figure>

Line 7 calls `compute()`, and nearly all of the time in that call went to the
hash on line 5. [Understanding the heatmap output](#understanding-the-heatmap-output)
explains why the two lines share the percentage.

Chronon starts sampling, runs the cell in your notebook's own namespace, and
stops sampling when the cell finishes. The cell can therefore use the variables
and imports of the notebook. It differs from a normal cell in these ways:

- The cell must be plain Python. Other magics, `!` shell commands, and
  top-level `await` raise `SyntaxError`.
- The value of the last expression is not displayed. Use `print()` or `display()`.
- If the cell raises an exception, there is no heatmap and `--output` saves
  no file.

!!! tip "The cell must do enough work"

    A cell that completes in a few milliseconds produces too few samples for a
    useful heatmap. Aim for at least 100 ms. If the heatmap is blank, or the
    output says "No samples collected", increase the iteration count or the data
    size.


## Magic arguments

Options go on the first line, after `%%profile`:

```python
%%profile --duration 15 --mode cpu
# your code here
```

| Argument | Short | Default | Description |
|----------|-------|---------|-------------|
| `--duration` | `-d` | until cell finishes | Maximum time to sample, in seconds. Values under 0.1 are raised to 0.1. When the time is up, sampling stops and the cell keeps running. |
| `--interval` | `-i` | `100` | Sample interval in microseconds. Lower values give finer resolution but higher overhead. |
| `--mode` | `-m` | `wall` | Which samples to keep: `wall` (all), `cpu`, `gil`, or `exception`. The `exception` mode needs a Python 3.15 kernel. See [Profiling Modes](../guide/concepts.md#profiling-modes-and-thread-state). |
| `--opcodes` | | off | Record bytecode opcodes, for the [bytecode and specialization views](#bytecode-and-specialization-views). |
| `--subinterpreters` | | off | Include all Python interpreters. By default, capture only the main interpreter. |
| `--output` | `-o` | | Save the binary profile to a file. See [Saving profiles for later analysis](#saving-profiles-for-later-analysis). |

The short forms work the same way. This cell samples on-CPU work every 50
microseconds, for at most 10 seconds:

```python
%%profile -d 10 -m cpu -i 50
# your code here
```


## Understanding the heatmap output

The heatmap shows an estimate of the time beside each source line. Look for the
red lines first, then read their numbers.

### Color scale

The color of a line depends on the percentage beside it. It goes from pale yellow
at 0.1% through orange at 15% to red at 50%.

### Percentage and time columns

To the left of each source line, you will see:

- **Percentage**: The line's share of the time summed over all lines of the cell.
- **Time**: The number of samples on this line multiplied by the sample interval.

Lines without samples show none of these.

In the first example, `compute()` on line 7 took the whole run but shows only
50%, because the default view counts the same sample more than once. The time
column does not have this effect: all 91.2 ms belong to the call.

<figure class="chr-fig">
<svg viewBox="0 0 420 260" role="img" aria-labelledby="cumulative-half-title cumulative-half-desc">
  <title id="cumulative-half-title">Why a line that took the whole run shows 50%</title>
  <desc id="cumulative-half-desc">In the run, line 7 is on the stack all the time, and lines 4 and 5 run on top of it for the same 91.2 ms. The cumulative view puts the two side by side, so line 7 has 50% and lines 4 and 5 together have 50%.</desc>
  <text class="t-title t-start" x="4" y="16">THE RUN</text>
  <rect class="fig-panel fig-panel--strong" x="4" y="26" width="206" height="40" rx="3"/>
  <text x="107" y="50.5">lines 4 and 5</text>
  <rect class="fig-box fig-box--accent" x="4" y="66" width="206" height="40" rx="3"/>
  <text x="107" y="90.5">line 7</text>
  <path class="fig-line" d="M4 112 V119 H210 V112"/>
  <text x="107" y="136">91.2 ms</text>
  <text class="t-title t-start" x="4" y="172">CUMULATIVE VIEW</text>
  <rect class="fig-box fig-box--accent" x="4" y="182" width="206" height="40" rx="3"/>
  <rect class="fig-panel fig-panel--strong" x="210" y="182" width="206" height="40" rx="3"/>
  <text class="t-start" x="16" y="206.5">line 7</text>
  <text class="t-end" x="198" y="206.5">91.2 ms, 50%</text>
  <text class="t-start" x="222" y="206.5">lines 4 and 5</text>
  <text class="t-end" x="404" y="206.5">91.2 ms, 50%</text>
  <path class="fig-line" d="M4 228 V235 H416 V228"/>
  <text x="210" y="252">182.4 ms counted</text>
</svg>
<figcaption>Lines 4 and 5 run inside the call on line 7. The cumulative view counts the call and its body, so each gets half.</figcaption>
</figure>

Treat the times as a lower bound. Chronon usually samples less often than
`--interval` asks for, so the real run takes longer than the samples add up to. To
correct for this, see
[From percentages to seconds](how-to.md#self-time-finding-the-expensive-lines).

### Cumulative vs Self time

Two buttons in the toolbar switch between the views:

=== "Cumulative (default)"

    Each line's time **includes** the functions that the line calls. In the
    first example, line 7 shows 91.2 ms, all of it spent inside `compute()`.

    Use this view to find the calls that cost the most.

=== "Self"

    Each line's time **excludes** the Python functions that it calls. In the
    first example, line 7 becomes blank and line 5 rises to 96.9%.

    A C function such as `hashlib.sha256()` has no Python frame, so its time
    counts for the line that calls it.

    Use this view to find the lines that do the work.

Start with **cumulative** to find an expensive call, then select **self** to see
whether the time goes to that line or to the functions below it.

### Runtime stats bars

The bars at the top summarize what the thread was doing while it ran the cell's
code. Each one is a percentage of its samples. The sample count above the bars is
larger, because it includes all the threads of the kernel.

| Bar | Meaning |
|-----|---------|
| **GIL Held** | The thread held the global interpreter lock. |
| **GIL Free** | The thread did not hold it, for example during I/O or in NumPy code that releases it. |
| **GIL Wait** | The thread was waiting for the lock. Shown only on Python 3.15. |
| **GC** | Garbage collection was active. |
| **EXC** | The thread had an active exception. Always zero before Python 3.15, which is the first version to expose this state. |

There is no CPU bar. The `wall` mode does not record CPU state, and the `cpu` mode
keeps only samples on the CPU, so neither can show the fraction of time spent
there. To measure it, use a CLI `--mode all` capture and the
[Python analysis recipe](how-to.md#how-to-understand-whether-your-code-is-cpu-bound-or-io-bound).

### The flamegraph tab

The heatmap shows which line is slow. The **Flamegraph** tab shows the same
samples as a call tree, where each rectangle is a function and its width is
proportional to its time:

- **Hover** over a rectangle to see the function name, file, line,
  percentage, and sample count.
- **Click** to zoom into that subtree.
- Type in the **Search functions** box to highlight functions by name.
- Click **Reset Zoom** to zoom back out.
- Click **Invert** to show callers instead of callees.

The browser loads the flamegraph library from `d3js.org` and
`cdn.jsdelivr.net`, so this tab needs internet access. The heatmap does not.

### Bytecode and specialization views

Each source line compiles to several bytecode instructions, or opcodes. When a
single line is slow, `--opcodes` shows which of them took the time:

```python
%%profile --opcodes
total = 0
for i in range(2_000_000):
    total += i * 0.5
```

The toolbar then has two more buttons:

- **Bytecode**: Lists the opcodes of every line with their sample counts. The
  arrow beside a line opens only that line.
- **Specialization**: Colors each line by the share of its samples that ran
  specialized opcodes. CPython replaces an instruction that runs often with a
  faster version for the types it sees, as
  [Concepts](concepts.md#what-opcodes-reveal) explains. The greener the line, the
  more it benefits. Within a line, specialized expressions are green and generic
  ones are blue.

On Python 3.14, the panel for `total += i * 0.5` starts like this:

| Opcode | Samples |
|--------|--------:|
| `LOAD_NAME` | 95 |
| `STORE_NAME` | 93 |
| `BINARY_OP_EXTEND` (`BINARY_OP`) | 60 |
| `BINARY_OP_ADD_FLOAT` (`BINARY_OP`) | 35 |

The two `BINARY_OP` variants are the specialized multiplication and addition.
Twice as many samples went to loading and storing `total` and `i`, because names
at the top level of a cell are dictionary lookups. Inside a function, they
would be faster local variables.


## Saving profiles for later analysis

Chronon normally discards the profile after it has drawn the heatmap. To keep it,
name a file with `--output`:

```python
%%profile --output my_analysis.bin --mode cpu
import numpy as np

data = np.random.standard_normal(10_000_000)
np.sort(data)
np.fft.rfft(data)
```

The heatmap appears as usual, and the profile is saved as `my_analysis.bin` in the
notebook's working directory. Load it in a later cell to analyze it with the
Python API:

```python
import chronon
from collections import Counter

profile = chronon.read_profile("my_analysis.bin")
total = profile.sample_count or 1
print(f"Samples:  {total}")

gil_held = sum(1 for s in profile if s.has_gil)
print(f"GIL: {gil_held / total * 100:.0f}%")

line_times = Counter()
interval_us = profile.sample_interval_us
assert interval_us is not None
for sample in profile:
    if len(sample) == 0:
        continue
    leaf = sample[0]
    line_times[(leaf.file, leaf.line)] += interval_us

for (file, line), time_us in line_times.most_common(5):
    print(f"  {file}:{line}: {time_us / 1000:.1f}ms self")
```

The code of the cell appears under a temporary file name, such as
`/tmp/tmp296n0uxf.py`, with line 1 just below `%%profile`. The file also holds the
other threads of the kernel, most of which wait, so in `wall` mode they can lead
this list. To leave them out, keep the samples whose `thread_id` equals
`threading.get_native_id()`, called in a cell of the same kernel.

See the [How-To Guides](how-to.md) for what else you can do with a saved profile,
such as comparing it with another one or exporting its stacks.


## Programmatic rendering helpers

The heatmap also works outside notebooks. This example uses the files from the
[Tutorial](tutorial.md) to write one to an HTML file and print another in the
terminal:

```python
from pathlib import Path

import chronon
from chronon.visualization import render_heatmap_html, render_text_heatmap

profile = chronon.read_profile("profile.bin")
source = Path("target.py").read_text()

Path("heatmap.html").write_text(render_heatmap_html(source, profile, "target.py"))
print(render_text_heatmap(source, profile, "target.py", use_self=True))
```

Both functions take the source text, a `Profile`, and the path of the source file,
and return a string. Use a file captured with the Python API or `%%profile`: self
times are wrong for a file from the CLI, which has the opposite
[frame order](concepts.md#frames-and-their-ordering). A frame belongs to the
source file if its path or its file name is the same.

- **`render_heatmap_html(source_code, profile, source_file)`**: The notebook
  heatmap as HTML, for reports and dashboards. The magic also passes the keyword
  arguments `anchor_source_file` and `thread_id`, which limit the flamegraph and
  the runtime stats to stacks that pass through that file on that thread.
- **`render_text_heatmap(source_code, profile, source_file, use_self=False)`**: A
  heatmap with ANSI colors, for terminals and CI logs. It shows cumulative time
  unless you pass `use_self=True`.


## See also

- **[Tutorial](tutorial.md)**: Profile a program from a Python script.
- **[How-To Guides](how-to.md)**: Recipes for comparisons, export, and live
  monitoring.
- **[API Reference](reference.md)**: Every function, class, and enumeration.
- **[Profiling Modes](../guide/concepts.md#profiling-modes-and-thread-state)**: When
  to use the wall, CPU, GIL, and exception modes.
- **[Native Profiling](../guide/concepts.md#native-stack-unwinding)**: Stacks that
  include C, C++, and Rust frames, which the magic does not capture.
