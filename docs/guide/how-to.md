---
title: "Command-Line How-To Guides"
description: "Recipes for GIL contention, slow imports, native code, subprocesses, containers, core dumps, permissions, and troubleshooting."
---

# How-To Guides

Each recipe on this page solves one profiling problem: the command to run, what
you will see, and what to do with the result. The recipes are independent, so go
straight to the one that matches your situation. If you have not used Chronon
yet, start with the [Tutorial](tutorial.md).

| Your problem | Recipes |
|--------------|---------|
| The program is stuck, or it crashed | [Local variables](#how-to-inspect-local-variables), [core dumps](#how-to-analyze-a-core-dump) |
| The program is slow | [CPU mode](#how-to-profile-in-cpu-mode), [GIL contention](#how-to-identify-gil-contention), [slow imports](#how-to-find-slow-imports), [exceptions](#how-to-find-exception-handling-hotspots) |
| The time goes into compiled code | [Native stacks](#how-to-capture-hybrid-python-native-stacks), [JIT code](#how-to-profile-jit-compiled-code), [other binaries](#how-to-profile-a-non-python-binary), [debug symbols](#how-to-set-up-debug-symbols) |
| The work is spread over several workers | [Subinterpreters](#how-to-profile-subinterpreters), [subprocesses](#how-to-profile-subprocesses), [thread names](#how-to-identify-threads-by-name), [labels](#how-to-label-profiles-and-tell-captures-apart) |
| You want another viewer or a server | [Firefox Profiler](#how-to-output-to-firefox-profiler), [Speedscope](#how-to-output-to-speedscope), [pprof](#how-to-analyze-profiles-with-pprof), [Pyroscope](#how-to-send-profiles-to-pyroscope), [OpenTelemetry spans](#how-to-link-pyroscope-profiles-to-opentelemetry-spans) |
| You profile in production | [Binary captures](#how-to-capture-binary-profiles-for-later-analysis), [containers](#how-to-profile-an-application-in-a-container), [control channel](#how-to-use-the-control-channel-for-runtime-commands) |
| Chronon fails, or the profile looks wrong | [Permissions](#how-to-set-up-platform-permissions), [blocking mode](#how-to-use-blocking-mode-for-consistent-stacks), [troubleshooting](#how-to-troubleshoot-profiling-failures) |

In the commands, replace `12345` with the PID of your process, and script names such as
`pipeline.py` or `app.py` with your own. The [CLI Reference](cli-reference.md) lists
every flag, and [Concepts](concepts.md) explains the ideas behind them.

---

## How to inspect local variables

A process is stuck, perhaps in a deadlock, or behaves oddly, and you want to see the
values it is working with. Dump its stacks with `--locals`:

```bash
chronon dump --pid 12345 --locals
```

For a process that waits inside a function named `charge`, the output starts like
this:

```
● Stack dump for PID 12345
  Command line: python3 checkout.py

  Interpreter #0

    ◎ Thread 12345 IDLE
      Frame 0  charge @ /srv/app/checkout.py:12:5
          > 12 |     time.sleep(60)

             Arguments:
               order: Order<items={"book": 12.5}, order_id=4127, paid=False>
               currency: "EUR"

             Locals:
               total: 12.5
               retry_after: None
```

The thread sleeps at line 12 while it handles order 4127. The callers follow as
`Frame 1`, `Frame 2`, and so on. Function frames show arguments and local
variables, and module frames show globals. Objects expand to their attributes,
including `__slots__` inherited from a base class.

On Linux, add `--syscalls` to name the [system call](cli-reference.md#blocked-syscalls)
in which each thread is blocked, such as `recvfrom` for a thread that waits for a
socket.

In a deadlock, the dump shows the lock that each thread waits for, in a source line such
as `with stock:`. To find the thread that holds it, read the source of the other stacks
above the line where they stopped:

<figure class="chr-fig chr-moves" style="--t:8s">
<svg viewBox="0 0 360 196" role="img" aria-labelledby="deadlock-title deadlock-desc">
  <title id="deadlock-title">Two deadlocked threads and the two locks between them</title>
  <desc id="deadlock-desc">The thread in ship waits for the lock stock, which the thread in refund holds. That thread waits for the lock orders, which the thread in ship holds. The four arrows form a circle.</desc>
  <rect class="fig-box" x="10" y="8" width="120" height="50" rx="6"/>
  <text class="t-mono" x="70" y="30">ship</text>
  <text class="t-sm" x="70" y="47">thread</text>
  <rect class="fig-box" x="230" y="8" width="120" height="50" rx="25"/>
  <text class="t-mono" x="290" y="30">stock</text>
  <text class="t-sm" x="290" y="47">lock</text>
  <rect class="fig-box" x="230" y="138" width="120" height="50" rx="6"/>
  <text class="t-mono" x="290" y="160">refund</text>
  <text class="t-sm" x="290" y="177">thread</text>
  <rect class="fig-box" x="10" y="138" width="120" height="50" rx="25"/>
  <text class="t-mono" x="70" y="160">orders</text>
  <text class="t-sm" x="70" y="177">lock</text>
  <path class="fig-line fig-line--accent" d="M130 33 H228.5" marker-end="url(#arrow-accent)"/>
  <text class="t-accent" x="178" y="24">waits for</text>
  <path class="fig-line fig-line--accent" d="M230 163 H131.5" marker-end="url(#arrow-accent)"/>
  <text class="t-accent" x="182" y="154">waits for</text>
  <path class="fig-line" d="M290 58 V136.5" marker-end="url(#arrow)"/>
  <text class="t-sm t-end" x="280" y="99">held by</text>
  <path class="fig-line" d="M70 138 V59.5" marker-end="url(#arrow)"/>
  <text class="t-sm t-start" x="80" y="105">held by</text>
  <rect class="fig-ring fig-blink" x="10" y="8" width="120" height="50" rx="6" style="--at:0"/>
  <rect class="fig-ring fig-blink" x="230" y="8" width="120" height="50" rx="25" style="--at:2"/>
  <rect class="fig-ring fig-blink" x="230" y="138" width="120" height="50" rx="6" style="--at:4"/>
  <rect class="fig-ring fig-blink" x="10" y="138" width="120" height="50" rx="25" style="--at:6"/>
  <circle class="fig-dot fig-trip" cx="135" cy="33" r="5" style="--at:1;--x:90px"/>
  <circle class="fig-dot fig-trip" cx="290" cy="63" r="5" style="--at:3;--y:70px"/>
  <circle class="fig-dot fig-trip" cx="225" cy="163" r="5" style="--at:5;--x:-90px"/>
  <circle class="fig-dot fig-trip" cx="70" cy="133" r="5" style="--at:7;--y:-70px"/>
</svg>
<figcaption>Each thread waits for the lock that the other one holds, so neither can go on.</figcaption>
</figure>

In a terminal, strings are green, numbers are yellow, `None` and booleans are
magenta, and container brackets are blue. A `...` marker shows where Chronon cut
a large or deeply nested value: `...(+484)` means that 484 more items follow. A
value that contains itself appears as `<recursion>`.

By default, Chronon hides dunder attributes and internal slots, and shows at
most 10 attributes per object. To include the hidden ones and see up to 16,384
attributes or items per value, use `--locals=verbose`:

```bash
chronon dump --pid 12345 --locals=verbose
```

Chronon reads the values from memory and executes no code in the target, so you
can use this recipe on a production process. It also works on a
[core dump](#how-to-analyze-a-core-dump):

```bash
chronon dump --core /tmp/core.12345 --locals
```

[Local variable inspection](../internals/locals.md) explains how Chronon finds
and formats the values, and lists all limits.

---

## How to profile in CPU mode

Your program mixes computation and I/O, and you want to know which of the two
makes it slow. Capture the same workload twice, once in the default wall mode
and once in CPU mode:

```bash
chronon run -o wall.svg -- python3 pipeline.py
chronon run --mode cpu -o cpu.svg -- python3 pipeline.py
```

Wall mode keeps every sample, so `time.sleep()`, network waits, and lock waits
all appear. CPU mode leaves out threads that sleep or block. Open both files and
compare the widest functions:

- If a function is wide in both, it computes. Make it faster, or call it less
  often.
- If a function is wide only in `wall.svg`, it waits. Look for I/O, locks, or
  sleeps in its stack.
- If a function is wide only in `cpu.svg`, it computes, but the program spends most
  of its time waiting. Shorten the waits first.

<figure class="chr-fig">
<svg viewBox="0 0 360 188" role="img" aria-labelledby="wall-and-cpu-title wall-and-cpu-desc">
  <title id="wall-and-cpu-title">One pipeline in wall mode and in CPU mode</title>
  <desc id="wall-and-cpu-desc">In wall mode, fetch_data has 4,500 of 5,101 samples, and parse_records and transform share a narrow strip. CPU mode has no fetch_data, and the same two functions fill almost all of its 640 samples.</desc>
  <text class="t-title t-start" x="10" y="16">WALL MODE</text>
  <rect class="fig-box" x="10" y="26" width="298.9" height="38" rx="4"/>
  <text class="t-mono" x="159.45" y="49">fetch_data</text>
  <rect class="fig-box fig-box--accent" x="310.9" y="26" width="15.8" height="38" rx="3"/>
  <rect class="fig-box fig-box--accent" x="328.7" y="26" width="21.3" height="38" rx="3"/>
  <path class="fig-fill" d="M310.9 68 H350 V120 H10Z"/>
  <text class="t-sm" x="159.5" y="84">waits</text>
  <text class="t-accent t-end" x="340" y="102">computes</text>
  <rect class="fig-box fig-box--accent" x="10" y="124" width="151.3" height="38" rx="4"/>
  <text class="t-mono" x="85.65" y="147">parse_records</text>
  <rect class="fig-box fig-box--accent" x="163.3" y="124" width="186.7" height="38" rx="4"/>
  <text class="t-mono" x="256.65" y="147">transform</text>
  <text class="t-title t-start" x="10" y="182">CPU MODE</text>
</svg>
<figcaption>CPU mode drops the waiting. The thin strip that computes then fills the whole graph.</figcaption>
</figure>

On Linux, CPU mode also keeps threads that are ready to run and wait for a free
CPU. On an overloaded machine, a function can therefore look wider than the CPU
time it received.

If the process is already running, attach to it for a fixed time:

```bash
chronon run --mode cpu --pid 12345 --duration 30 -o cpu.svg
```

[Concepts: Wall time vs CPU time](concepts.md#comparing-wall-and-cpu-profiles)
has more about reading the two together.

---

## How to identify GIL contention

You added threads, and the program got no faster, or even slower. You suspect that the
threads compete for Python's global interpreter lock (GIL).

Capture the same workload in CPU mode and in GIL mode, which records a sample
only while the thread holds the lock:

```bash
chronon run --mode cpu --pid 12345 --duration 60 -o cpu.svg
chronon run --mode gil --pid 12345 --duration 60 -o gil.svg
```

Compare how many samples Chronon says it collected. Only one thread at a time can hold
the lock, so at the default rate of 100 samples per second, 60 seconds of GIL mode
give at most about 6,000 samples. A count close to that means that the lock was
almost always taken: four threads of Python code gave 5,992. With a low count, look for
the problem elsewhere: four threads in `hashlib`, which releases the lock, gave 24. This
does not work on a free-threaded build, where several threads count at the same time.

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 360 250" role="img" aria-labelledby="gil-threads-title gil-threads-desc">
  <title id="gil-threads-title">Three threads with the lock held and with the lock released</title>
  <desc id="gil-threads-desc">Time runs to the right. Three threads that run Python code hold the lock one after the other. Three threads in NumPy, which releases the lock, compute at the same time and finish in a third of the time.</desc>
  <rect class="fig-panel" x="2" y="2" width="356" height="246" rx="10"/>
  <text class="t-title t-start" x="16" y="27">PYTHON CODE</text>
  <text class="t-sm t-end" x="304" y="27">time</text>
  <path class="fig-line" d="M310 23 H341.1" marker-end="url(#arrow)"/>
  <text class="t-title t-start" x="16" y="147">NUMPY</text>
  <text class="t-sm t-start" x="16" y="53">thread 1</text>
  <rect class="fig-box fig-box--accent fig-in-1" x="84" y="38" width="86" height="22" rx="3"/>
  <text class="t-sm t-start" x="16" y="173">thread 1</text>
  <rect class="fig-box fig-in-1" x="84" y="158" width="86" height="22" rx="3"/>
  <text class="t-sm t-start" x="16" y="83">thread 2</text>
  <path class="fig-line fig-line--faint fig-in-1" d="M84 79 H170"/>
  <rect class="fig-box fig-box--accent fig-in-2" x="170" y="68" width="86" height="22" rx="3"/>
  <text class="t-sm t-start" x="16" y="203">thread 2</text>
  <rect class="fig-box fig-in-1" x="84" y="188" width="86" height="22" rx="3"/>
  <text class="t-sm t-start" x="16" y="113">thread 3</text>
  <path class="fig-line fig-line--faint fig-in-1" d="M84 109 H170"/>
  <path class="fig-line fig-line--faint fig-in-2" d="M170 109 H256"/>
  <rect class="fig-box fig-box--accent fig-in-3" x="256" y="98" width="86" height="22" rx="3"/>
  <text class="t-sm t-start" x="16" y="233">thread 3</text>
  <rect class="fig-box fig-in-1" x="84" y="218" width="86" height="22" rx="3"/>
</svg>
<figcaption>Python code holds the lock (gold), so threads take turns. NumPy releases it, and they compute at once.</figcaption>
</figure>

If the lock is busy, open both files and compare the widest functions:

- If a function is wide in both, it computes while it holds the lock, and no
  other thread can run Python code meanwhile. Move that work to separate
  processes, or to a library that releases the GIL.
- If a function is wide only in `cpu.svg`, it releases the lock while it
  computes, as NumPy and `hashlib` do for large inputs. It can already run in
  parallel with other threads.

<figure class="chr-fig">
<svg viewBox="0 0 360 184" role="img" aria-labelledby="cpu-and-gil-title cpu-and-gil-desc">
  <title id="cpu-and-gil-title">The same program in cpu.svg and in gil.svg</title>
  <desc id="cpu-and-gil-desc">In cpu.svg, a Python loop has 38% of the width and NumPy has 62%. In gil.svg, NumPy is gone and the Python loop, which holds the GIL, fills the whole width.</desc>
  <text class="t-mono t-off t-start" x="18" y="16">cpu.svg</text>
  <rect class="fig-box fig-box--accent" x="10" y="26" width="128" height="38" rx="4"/>
  <text x="74" y="50">Python loop</text>
  <rect class="fig-box" x="140" y="26" width="210" height="38" rx="4"/>
  <text x="245" y="50">NumPy</text>
  <path class="fig-fill" d="M10 68 H138 L350 136 H10Z"/>
  <text class="t-accent" x="74" y="86">holds the GIL</text>
  <text class="t-sm" x="245" y="82">releases the GIL</text>
  <text class="t-mono t-off t-start" x="18" y="128">gil.svg</text>
  <rect class="fig-box fig-box--accent" x="10" y="140" width="340" height="38" rx="4"/>
  <text x="180" y="164">Python loop</text>
</svg>
<figcaption>The Python loop is wide in both files: it holds the GIL. NumPy is wide only in <code>cpu.svg</code>: it can run in parallel.</figcaption>
</figure>

To see when each thread holds the lock, capture a timeline for
[Firefox Profiler](#how-to-output-to-firefox-profiler):

```bash
chronon run --duration 60 --format gecko -o gil.gecko.json --pid 12345
```

Each thread gets `Has GIL` and `No GIL` markers. Omit `--mode gil` here: the
Gecko format records the full state of every thread and rejects that mode.

[Concepts: GIL mode](concepts.md#gil-mode) works through this comparison with
flamegraphs.

---

## How to find slow imports

Your program takes too long to start, and you suspect its imports. Profile the
startup at a higher rate than the default of 100 samples per second, because many
imports finish within a few milliseconds:

```bash
chronon run --rate 2k -- python3 startup.py
```

Open `profile.svg` and look for wide frames named `<import ...>`, such as
`<import torch>`. Each one covers the import of one module and of everything that
module imports in turn. Follow the stack to the last wide import to find the module
that costs the time. If the program does not need it at startup, move the import
into the function that uses it.

<figure class="chr-fig">
<svg viewBox="0 0 420 240" role="img" aria-labelledby="slow-startup-title slow-startup-desc">
  <title id="slow-startup-title">Flamegraph of a slow startup</title>
  <desc id="slow-startup-desc">From the bottom: all, with 481 samples. On it startup.py, then import billing with 438 samples, billing.py, and import tax_rates with 436 samples. Above that is only the code of tax_rates.py itself. The imports of json and logging are narrow towers at the left.</desc>
  <rect class="fig-box" x="11" y="206" width="398" height="28" rx="3"/>
  <text class="t-sm" x="210" y="224">all: 481 samples</text>
  <rect class="fig-box" x="16.8" y="174" width="392.2" height="28" rx="3"/>
  <text class="t-sm" x="212.9" y="192">startup.py</text>
  <rect class="fig-box" x="16.8" y="142" width="5.5" height="28" rx="1.8"/>
  <rect class="fig-box" x="24.3" y="142" width="20.5" height="28" rx="3"/>
  <rect class="fig-box" x="46.8" y="142" width="362.2" height="28" rx="3"/>
  <text class="t-mono" x="227.9" y="160">&lt;import billing&gt;</text>
  <rect class="fig-box" x="24.3" y="110" width="20.5" height="28" rx="3"/>
  <rect class="fig-box" x="46.8" y="110" width="362.2" height="28" rx="3"/>
  <text class="t-sm" x="227.9" y="128">billing.py</text>
  <rect class="fig-box" x="24.3" y="78" width="17" height="28" rx="3"/>
  <rect class="fig-box fig-box--accent" x="46.8" y="78" width="362.2" height="28" rx="3"/>
  <text class="t-mono" x="227.9" y="96">&lt;import tax_rates&gt;</text>
  <rect class="fig-box" x="24.3" y="46" width="17" height="28" rx="3"/>
  <rect class="fig-box" x="46.8" y="46" width="362.2" height="28" rx="3"/>
  <text class="t-sm" x="227.9" y="64">tax_rates.py, its own code</text>
  <text class="t-accent" x="227.9" y="34">the last wide import</text>
</svg>
<figcaption>Follow the wide frames up to the last import. Above it, <code>tax_rates.py</code> runs its own code.</figcaption>
</figure>

These frames stand in for the functions of Python's import machinery, such as
`_find_and_load_unlocked`, `_gcd_import`, and `_call_with_frames_removed`.
To debug the machinery itself, keep the original frames with `--show-importlib`:

```bash
chronon run --show-importlib -- python3 startup.py
```

If you made a [binary capture](#how-to-capture-binary-profiles-for-later-analysis)
with `--show-importlib`, you can still remove those frames when you replay it:

```bash
chronon replay profile.bin --hide-importlib -o profile.svg
```

The replay removes the frames without adding `<import ...>` frames in their
place. On a default capture, `--hide-importlib` has no effect.

---

## How to find exception-handling hotspots

Your code uses exceptions for control flow, such as a `KeyError` for each cache
miss, and you want to know what that costs. Exception mode records a sample only
while a thread has an active exception: one that is propagating, or one that an
`except` block is handling.

This mode requires a target that runs Python 3.15, the first version that
exposes this state. With an older version, Chronon stops with an error.

```bash
chronon run --mode exception --pid 12345 --duration 30
```

Everything in this profile ran during exception handling. In the following
program, `parse_value` appears because `process_batch` calls it from an `except`
block:

```python
def process_batch(items):
    cache = {}
    results = []
    for item in items:
        try:
            results.append(cache[item])
        except KeyError:
            value = parse_value(item)  # the KeyError is still active here
            cache[item] = value
            results.append(value)
    return results
```

<figure class="chr-fig">
<svg viewBox="0 0 360 150" role="img" aria-labelledby="exception-mode-title exception-mode-desc">
  <title id="exception-mode-title">The part of a cache miss that exception mode records</title>
  <desc id="exception-mode-desc">One item over time: cache[item] raises a KeyError, the except block calls parse_value, and the next item follows. Samples from the raise to the end of the except block are recorded. The others are not.</desc>
  <text class="t-accent" x="112" y="18">KeyError</text>
  <text class="t-accent" x="262" y="18">except ends</text>
  <rect class="fig-fill" x="112" y="28" width="150" height="86"/>
  <path class="fig-line fig-line--accent" d="M112 26 V114 M262 26 V114"/>
  <rect class="fig-box" x="10" y="42" width="96" height="34" rx="4"/>
  <text class="t-mono" x="58" y="63">cache[item]</text>
  <rect class="fig-box fig-box--accent" x="118" y="42" width="138" height="34" rx="4"/>
  <text class="t-mono" x="187" y="63">parse_value()</text>
  <rect class="fig-box" x="268" y="42" width="82" height="34" rx="4"/>
  <text x="309" y="63.5">next item</text>
  <circle class="fig-dot fig-dot--quiet" cx="37" cy="95" r="4"/>
  <circle class="fig-dot fig-dot--quiet" cx="67" cy="95" r="4"/>
  <circle class="fig-dot fig-dot--quiet" cx="97" cy="95" r="4"/>
  <circle class="fig-dot" cx="127" cy="95" r="4"/>
  <circle class="fig-dot" cx="157" cy="95" r="4"/>
  <circle class="fig-dot" cx="187" cy="95" r="4"/>
  <circle class="fig-dot" cx="217" cy="95" r="4"/>
  <circle class="fig-dot" cx="247" cy="95" r="4"/>
  <circle class="fig-dot fig-dot--quiet" cx="277" cy="95" r="4"/>
  <circle class="fig-dot fig-dot--quiet" cx="307" cy="95" r="4"/>
  <circle class="fig-dot fig-dot--quiet" cx="337" cy="95" r="4"/>
  <text class="t-sm" x="58" y="136">not recorded</text>
  <text class="t-accent" x="187" y="136">recorded</text>
  <text class="t-sm" x="309" y="136">not recorded</text>
</svg>
<figcaption>Each dot is a sample. Exception mode keeps those from the <code>KeyError</code> to the end of the <code>except</code> block.</figcaption>
</figure>

If a wide frame belongs to a lookup that usually fails, test the condition first,
for example with `dict.get`. To see which share of the run involves exceptions,
compare the number of samples with a wall-mode capture of the same length.

---

## How to use blocking mode for consistent stacks

Your profile lost many samples, or your program relies on generators or async
code. By default, Chronon reads a thread's stack while the thread keeps
running. If the stack changes during the read, the frames no longer fit together.
Chronon then retries, and discards the sample if every attempt fails.

First measure the loss:

```bash
chronon run --show-stats -- python3 pipeline.py
```

Look for `Incomplete walk` under "Failed Sample Statistics", which says
`No failed samples recorded` if there are none. If these errors stay below a few
percent and your program makes little use of generators or async code, keep the
default. Otherwise use blocking mode, which stops the thread while Chronon reads its
stack:

```bash
chronon run --blocking --rate 1k --show-stats -- python3 pipeline.py
```

A stopped thread cannot change its stack, so the frames always fit together. In
exchange, the target pauses for every sample. The statistics show the price:

```
  Target stopped % of runtime: 0.4%
  Estimated stop-induced slowdown: 0.4% slower (1.00x)
```

!!! warning

    Start blocking mode at `--rate 1k` or lower. The pauses add up with the
    rate, and a busy machine makes each one longer. If you need finer
    resolution, raise the rate in steps and check the slowdown each time.

On Python 3.13 and 3.14, the error count does not show all the damage. If a
generator or coroutine yields just before Chronon reads its frame, the sample can lose
the outer callers, and Chronon cannot tell that they are missing.

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 360 176" role="img" aria-labelledby="generator-title generator-desc">
  <title id="generator-title">A generator yields just before Chronon reads it</title>
  <desc id="generator-desc">The generator clean stands on load and main. Chronon has found clean and will read it. First, clean yields and comes off the stack. Chronon then reads clean and finds no caller.</desc>
  <rect class="fig-box fig-box--muted" x="10" y="54" width="140" height="34" rx="4"/>
  <rect class="fig-box" x="10" y="94" width="140" height="34" rx="4"/>
  <text class="t-mono" x="80" y="115">load</text>
  <rect class="fig-box" x="10" y="134" width="140" height="34" rx="4"/>
  <text class="t-mono" x="80" y="155">main</text>
  <g class="fig-in-2">
    <text class="t-mono" x="180" y="62">yield</text>
    <path class="fig-line" d="M158 71 H201.1" marker-end="url(#arrow)"/>
  </g>
  <g class="fig-move-2" style="--x:200px">
    <rect class="fig-mask" x="10" y="54" width="140" height="34" rx="4"/>
    <rect class="fig-box" x="10" y="54" width="140" height="34" rx="4"/>
    <text class="t-mono" x="80" y="75">clean</text>
    <g class="fig-in-1">
      <text class="t-accent" x="80" y="16">Chronon</text>
      <path class="fig-line fig-line--accent" d="M80 23 V49.1" marker-end="url(#arrow-accent)"/>
      <text class="t-sm fig-out-3 t-end" x="70" y="39">will read</text>
    </g>
    <g class="fig-in-3">
      <rect class="fig-ring" x="10" y="54" width="140" height="34" rx="4"/>
      <text class="t-accent t-start" x="90" y="39">reads</text>
    </g>
  </g>
  <g class="fig-in-3">
    <path class="fig-line fig-line--accent" d="M280 93 V121.1" marker-end="url(#arrow-accent)"/>
    <text class="t-accent" x="280" y="142">no caller</text>
  </g>
</svg>
<figcaption>At <code>yield</code>, <code>clean</code> comes off the stack. Chronon reads it a moment later and finds no caller.</figcaption>
</figure>

In the capture below, that happened to 35% of the samples, with 0 errors:

<figure class="chr-fig">
<svg viewBox="0 0 360 170" role="img" aria-labelledby="lost-callers-title lost-callers-desc">
  <title id="lost-callers-title">Generators that lost their callers in a default capture</title>
  <desc id="lost-callers-desc">At the left, clean stands on load, main and module, as it should. At the right, clean and read_rows stand directly on all, without the functions that called them. They are 35% of the samples.</desc>
  <rect class="fig-box" x="10" y="8" width="128.9" height="28" rx="4"/>
  <text class="t-mono" x="74.45" y="26">clean</text>
  <rect class="fig-box" x="10" y="40" width="220.5" height="28" rx="4"/>
  <text class="t-mono" x="120.25" y="58">load</text>
  <rect class="fig-box" x="10" y="72" width="220.5" height="28" rx="4"/>
  <text class="t-mono" x="120.25" y="90">main</text>
  <rect class="fig-box" x="10" y="104" width="220.5" height="28" rx="4"/>
  <text class="t-mono" x="120.25" y="122">&lt;module&gt;</text>
  <rect class="fig-box" x="10" y="136" width="340" height="28" rx="4"/>
  <text class="t-mono" x="180" y="154">all</text>
  <rect class="fig-box fig-box--accent" x="232.5" y="104" width="45.4" height="28" rx="3"/>
  <text class="t-sm" x="255.2" y="122">clean</text>
  <rect class="fig-box fig-box--accent" x="279.9" y="104" width="70.1" height="28" rx="3"/>
  <text class="t-sm" x="314.95" y="122">read_rows</text>
  <text class="t-accent" x="291.25" y="92">lost their callers</text>
</svg>
<figcaption>The gold generators stand directly on <code>all</code>, without the functions that called them.</figcaption>
</figure>

On Python 3.15, the time of a generator can go to the function that consumes it, and the
error count does not show that either. If your program relies on generators or async
code, use `--blocking` even if the error count is low.

[Internals: Blocking vs Non-blocking](../internals/blocking-mode.md) explains how
stacks tear and how Chronon stops a thread.

---

## How to capture hybrid Python + native stacks

A Python function accounts for most samples, but you suspect that a C extension or
another compiled library does the work. A default profile stops at the Python
caller. Add `--native` to see the native functions that it calls:

```bash
chronon run --native -- python3 pipeline.py
chronon run --native --pid 12345
```

Each sample now combines the thread's native stack with its Python frames. Frames
from extensions and system libraries appear where they were called. The interpreter's
own functions are hidden. Add `--show-python-runtime` to keep them.
[Concepts: Native stack unwinding](concepts.md#native-stack-unwinding) explains how
Chronon joins the two stacks. To see kernel functions as well, use
[perf mode](concepts.md#perf-mode).

### Example

This program computes a covariance matrix and its singular value decomposition
(SVD). NumPy hands both steps to compiled libraries, BLAS and LAPACK:

```python
# native_demo.py
import numpy as np

def simulate_returns(n_assets=1500, n_days=2000):
    """Generate random daily returns."""
    rng = np.random.default_rng(42)
    return rng.standard_normal((n_days, n_assets)) * 0.02

def compute_risk(returns):
    """Covariance + SVD - hits BLAS dsyrk and LAPACK dgesdd."""
    cov = returns.T @ returns / len(returns)
    U, s, Vt = np.linalg.svd(cov)
    return s

if __name__ == "__main__":
    returns = simulate_returns()
    for _ in range(5):
        compute_risk(returns)
```

Without `--native`, you can see that `compute_risk` dominates, but the
flamegraph stops at `svd`, NumPy's Python wrapper:

```bash
chronon run -- python3 native_demo.py
```

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/native_python_only.svg"
          aria-label="Python-only flamegraph">
    <img src="../images/native_python_only.svg" alt="Python-only flamegraph" />
  </object>
  <div class="caption">Python frames only: the stack ends at NumPy's <code>svd</code>, with 90% of the samples.</div>
</div>

With `--native`, the same time divides into BLAS and LAPACK routines: `dsyrk`
(the covariance, a matrix multiplied by its own transpose), `dgesdd` (SVD), `dgebrd`
(bidiagonal reduction inside the SVD), `dgemm` (matrix multiply, also inside the SVD),
and `dlange` (matrix norm). The exact names depend on your NumPy build. The
wheels from PyPI, for example, call the SVD routine `scipy_dgesdd_64_`.

```bash
chronon run --native -- python3 native_demo.py
```

This capture ran with `OPENBLAS_NUM_THREADS=4`. The number of BLAS threads changes
the shares, so yours will differ:

<div class="flamegraph-embed flamegraph-embed--scrollable">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/native_hybrid.svg"
          aria-label="Hybrid flamegraph showing Python and native frames">
    <img src="../images/native_hybrid.svg" alt="Hybrid flamegraph showing Python and native frames" />
  </object>
  <div class="caption">With <code>--native</code>: the LAPACK routine <code>dgesdd</code> accounts for 84% of the samples, and <code>dgebrd</code> inside it for 38%.</div>
</div>

Native stacks cost more per sample, because Chronon stops the thread, copies its
registers, and unwinds the machine stack. If you only need Python functions, the
default mode is faster and its output is easier to read.

!!! note

    Above 100,000 samples per second, or with `--rate max`, `--native` can slow
    the target substantially. Chronon prints a warning and suggests
    `--rate 100k` or lower.

If the native frames have names such as `fun_1130`, see
[How to set up debug symbols](#how-to-set-up-debug-symbols).

---

## How to profile JIT-compiled code

Your Python application calls machine code that is generated while it runs, such
as a Numba function, and a default profile attributes that work to the Python
caller. On 64-bit Linux, a native capture can show the generated functions by
name, if the runtime registers its code through the GDB JIT interface, which
debuggers use for the same purpose.

### Numba example

Add Numba to the [uv project from the tutorial](tutorial.md#installation).

```bash
uv add numba
```

Save this program as `jit_demo.py`:

```python
--8<-- "docs/guide/examples/jit_demo.py"
```

Capture it with `NUMBA_DEBUGINFO=1`. Numba reads the variable before it compiles,
and then includes the information that Chronon needs to find the callers of the
generated code:

```bash
NUMBA_DEBUGINFO=1 uv run chronon run --native -o jit.svg -- python jit_demo.py
```

Open `jit.svg` and search for `accumulate`. The generated function sits on top of
the Python code that calls it, in a module named `[jit-...]`, and the C library's
`sin` sits on top of that. The profile also contains the initial compilation. If
`<truncated tail>` appears in place of callers, check that the variable was set.

### LLVM JITs

Other runtimes built on LLVM work too, if they register the ELF objects that they
generate. LLVM alone does not guarantee this, and `NUMBA_DEBUGINFO=1` has no effect
outside Numba, so enable the support in the runtime before you start it:

- MCJIT has [debugger support](https://llvm.org/docs/DebuggingJITedCode.html) that
  implements the interface.
- ORC applications can use a facility such as
  [`ELFDebugObjectPlugin`](https://llvm.org/docs/doxygen/classllvm_1_1orc_1_1ELFDebugObjectPlugin.html).

Chronon finds the registered objects through the `__jit_debug_descriptor` symbol,
which the executable or a loaded library must expose. The objects must contain the
addresses at which the code runs, and readable, relocated `.eh_frame` data so that
Chronon can find the callers of a generated function.

For a standalone LLVM JIT application, use native-only capture:

```bash
chronon run --native-only -o llvm-jit.svg -- ./my-jit-program
```

Replace `./my-jit-program` with your executable, then open the profile and search
for the name of a generated function. For an LLVM JIT inside a Python application,
use `--native` instead to keep the Python callers.

### Perf capture and attachment

[Perf mode](concepts.md#perf-mode) (`--perf`) also resolves generated functions.
Numba needs the same variable:

```bash
NUMBA_DEBUGINFO=1 uv run chronon run --perf --format binary -o jit.bin \
    -- python jit_demo.py
uv run chronon replay jit.bin -o jit-perf.svg
```

If you plan to attach with `--pid`, start the application itself with
`NUMBA_DEBUGINFO=1`. Setting the variable for Chronon cannot change code that the
target has already compiled.

To attach in perf mode, also start the application with `-X perf` or
`PYTHONPERFSUPPORT=1`. Without either, Chronon prints a warning and records
everything except the Python frames. See
[CLI Reference: Perf mode](cli-reference.md#perf-mode).

### Limits and incomplete stacks

Generated functions have names but no file or line, because Chronon does not read
their source locations. If the runtime does not register its code, expect
unresolved addresses or incomplete stacks.

Chronon looks for new registrations at most once every 100 ms, or sooner when the
memory mappings of the target change. It can miss code that is registered for less
time than that.

Perf mode copies at most 65,528 bytes of stack per sample, so it loses the callers
of a generated function with a larger frame. For such code, use `--native` with a
larger stack copy:

```bash
NUMBA_DEBUGINFO=1 uv run chronon run --native --native-stack-size 1048576 \
    -o jit-large-stack.svg -- python jit_demo.py
```

`chronon dump --core` also shows generated functions with `--native` or
`--native-only`. The core must contain the registrations, the generated ELF images,
and the unwind data, and the original executable and shared libraries must still be
available. See [Linux JIT code](../internals/native-unwinding.md#linux-jit-code) for
the full limits.

---

## How to profile a non-Python binary

You want to profile a compiled executable, such as a C, C++, Rust, or Go program.
Chronon normally stops with an error if the target is not a Python process. Use
`--native-only` to skip that check and capture the native stacks:

```bash
chronon run --native-only -- /usr/bin/myapp arg1 arg2
chronon run --native-only --pid 12345
```

Chronon writes `profile.svg`, which you read like any other flamegraph: the widest
functions account for the most samples. If the frames have names such as
`fun_1130`, see [How to set up debug symbols](#how-to-set-up-debug-symbols).

---

## How to set up debug symbols

Your profile shows unknown native frames: a module and an offset, such as
`<app+0x1132>`, or a generated name, such as `fun_1130`. The binary was stripped:
its function names were removed to save space. Give Chronon the matching debug
information, then capture again and check that real names appear.

### Linux: local debug files and debuginfod

For your own code, compile with debug information (`-g` in GCC and Clang).

For packages from your distribution, use its debuginfod server. Chronon
downloads the debug files it needs and caches them:

```bash
# Ubuntu
export DEBUGINFOD_URLS="https://debuginfod.ubuntu.com"

# Debian
export DEBUGINFOD_URLS="https://debuginfod.debian.net"

# Fedora
export DEBUGINFOD_URLS="https://debuginfod.fedoraproject.org/"

# Arch Linux
export DEBUGINFOD_URLS="https://debuginfod.archlinux.org"
```

Without network access, install the debug packages of your distribution. Chronon
finds their files under `/usr/lib/debug` through the Build ID, an identifier that
the linker stores in each binary:

<figure class="chr-fig">
<svg viewBox="0 0 360 200" role="img" aria-labelledby="debug-file-title debug-file-desc">
  <title id="debug-file-title">A stripped binary and the debug file with the same ID</title>
  <desc id="debug-file-desc">Your binary has the code, and a debug file has the names. Both carry the ID 00db9c. The binary alone gives the frame name fun_1130, and together they give load_rows.</desc>
  <text class="t-title" x="80" y="16">YOUR BINARY</text>
  <text class="t-title" x="280" y="16">DEBUG FILE</text>
  <rect class="fig-box" x="10" y="26" width="140" height="80" rx="6"/>
  <rect class="fig-box" x="210" y="26" width="140" height="80" rx="6"/>
  <text x="80" y="50">code, no names</text>
  <text x="280" y="50">names</text>
  <rect class="fig-box fig-box--accent" x="24" y="66" width="112" height="28" rx="14"/>
  <rect class="fig-box fig-box--accent" x="224" y="66" width="112" height="28" rx="14"/>
  <text class="t-mono" x="80" y="84">ID 00db9c</text>
  <text class="t-mono" x="280" y="84">ID 00db9c</text>
  <path class="fig-line fig-line--accent" d="M150 80 H210"/>
  <text class="t-accent" x="180" y="70">same</text>
  <path class="fig-line" d="M80 106 V154.5" marker-end="url(#arrow)"/>
  <text class="t-sm t-start" x="92" y="140">alone</text>
  <path class="fig-line fig-line--accent" d="M280 106 V154.5" marker-end="url(#arrow-accent)"/>
  <text class="t-sm t-start" x="292" y="140">together</text>
  <rect class="fig-box" x="10" y="156" width="140" height="36"/>
  <text class="t-mono" x="80" y="178">fun_1130</text>
  <rect class="fig-box fig-box--accent" x="210" y="156" width="140" height="36"/>
  <text class="t-mono" x="280" y="178">load_rows</text>
</svg>
<figcaption>The names are in a second file. The same ID tells Chronon that the two files belong together.</figcaption>
</figure>

If your debug files are elsewhere, list the directories, separated by colons:

```bash
export CHRONON_DEBUG_DIRS="/opt/debug:/usr/lib/debug"
```

Chronon checks [GSYM files](#gsym-files-for-faster-symbol-loading), then debug
files, and last the symbols left in the binary itself, which normally still name the
functions it exports. If `DEBUGINFOD_URLS` is set, Chronon asks the server before it
uses debug files outside `/usr/lib/debug`. Unset it to use only your local files.
[Finding debug info on Linux](../internals/modules-and-symbols.md#finding-debug-info-on-linux)
has the details.

### macOS: dSYM bundles

On macOS, debug information can live in a dSYM bundle, a directory named after the
binary. Keep `app.dSYM` beside `app`. By default, Xcode generates the bundle only
for release builds. For any other binary compiled with `-g`, create it with
`dsymutil`:

```bash
dsymutil ./app
```

### GSYM files for faster symbol loading

Large debug files take time to parse. On Linux, Chronon can use GSYM instead, a
compact symbol format that it maps into memory and searches directly. To build
missing GSYM files in the background while you profile, pass `--with-gsym` or
set `CHRONON_WITH_GSYM=true`:

```bash
chronon run --native --with-gsym -- python3 pipeline.py
```

A low-priority child process converts one file at a time and stores the result in
`$XDG_CACHE_HOME/chronon/gsym`, or `~/.cache/chronon/gsym` if that variable is
not set. Later captures read this cache even without the flag. Set
`CHRONON_GSYM_CACHE_DIR` to use another directory. Custom builds can change the
default with `CHRONON_DEFAULT_GSYM_CACHE_DIR`.

You can also create a file yourself with
[`gsymtool`](https://github.com/pablogsal/gsym-rs):

```bash
gsymtool convert ./app -o ./app.gsym
```

Put `app.gsym` beside `app`, or install it under a debug directory as
`.build-id/ab/cdef....gsym` or `<absolute/path/to/app>.gsym`. Chronon uses the
file only if its Build ID matches the binary. GSYM applies to
`--native-symbols full`, which is the default and which `--with-gsym` implies.

---

## How to profile subinterpreters

Your application runs several Python interpreters inside one process, and the work
of all but one is missing from the profile. By default, `chronon run` captures only
the main interpreter, ID 0. Add `--subinterpreters` to include the others:

```bash
chronon run --subinterpreters --pid 12345
```

For work in separate processes, see
[How to profile subprocesses](#how-to-profile-subprocesses) instead.

To see the difference, save this program as `subinterpreter_demo.py`. It needs
CPython 3.14 or newer for
[`concurrent.interpreters`](https://docs.python.org/3.14/library/concurrent.interpreters.html):

```python
--8<-- "docs/guide/examples/subinterpreter_demo.py"
```

Capture it with and without the option:

```bash
chronon run -o main-interpreter.svg -- python3.14 subinterpreter_demo.py
chronon run --subinterpreters -o all-interpreters.svg \
    -- python3.14 subinterpreter_demo.py
```

Search for `calculate` in both files. In `main-interpreter.svg` the stack ends at
`Interpreter._call`, because the work happens in the other interpreter. In
`all-interpreters.svg` it continues through `<interpreter 1>` to `calculate`.

When one interpreter calls another on the same OS thread, as here, Chronon joins
their frames into one stack that counts as one sample. Frames such as
`<interpreter 1>` mark where each interpreter's part begins. The IDs depend on
the target process. In wall mode, sleeping threads stay visible even after they
release the GIL.

You cannot combine `--subinterpreters` with `--native-only` or `--perf`. The option
controls Python frames only: with `--native --native-all-threads`, the threads of
other interpreters appear as native stacks even without it.

The Python API accepts `subinterpreters=True`. See
[Python API: Subinterpreters](../python-api/how-to.md#how-to-profile-subinterpreters).

---

## How to profile subprocesses

Your application starts worker processes, for example with `multiprocessing`,
`subprocess`, `concurrent.futures.ProcessPoolExecutor`, or a server that forks its
workers, such as Gunicorn. By default Chronon profiles only the process you name.
Add `--subprocesses` to profile the whole process tree:

```bash
chronon run --subprocesses -- python3 parallel_etl.py
chronon run --subprocesses --pid 12345
```

Chronon watches the tree and starts a child profiler for each Python process that
appears in it. Each child profiler writes its own output file and runs until its
process exits or the capture of the target ends. The processes in between do not
have to be Python, so Chronon also finds a worker started by a shell script, and
keeps profiling it after the script exits.

On Linux, `--subprocesses` together with `--blocking`, `--native`, `--native-only`,
or `--syscalls` can need
[additional permissions](#how-to-set-up-platform-permissions).

### Example

This program starts four worker processes, and each one does matrix math on its own
chunk of data:

```python
# subprocess_demo.py
from multiprocessing import Process
import numpy as np

def process_chunk(chunk_id):
    """Each worker does matrix math on its chunk."""
    rng = np.random.default_rng(chunk_id)
    data = rng.standard_normal((5_000_000, 10))
    data = (data - data.mean(axis=0)) / data.std(axis=0)
    cov = data.T @ data / len(data)
    np.linalg.eigh(cov)

if __name__ == "__main__":
    procs = [Process(target=process_chunk, args=(i,)) for i in range(4)]
    for p in procs:
        p.start()
    for p in procs:
        p.join()
```

```bash
chronon run --subprocesses -o profile.svg -- python3 subprocess_demo.py
```

```
● Running: python3 subprocess_demo.py
● Attaching to process 97585...
● Profiling (Ctrl-C to stop)...
● Subprocess tracking enabled (python attach; --mode wall; Python children only; grace 1.5s)
● Tracking subprocess 97586 -> profile.97586.svg
● Tracking subprocess 97587 -> profile.97587.svg
● Tracking subprocess 97588 -> profile.97588.svg
● Tracking subprocess 97589 -> profile.97589.svg
● Attached subprocess 97586 (python)
● Attached subprocess 97588 (python)
● Attached subprocess 97587 (python)
● Attached subprocess 97589 (python)
● Shutting down 4 subprocess profiler(s)...
● Subprocess shutdown complete
● Subprocess summary: 4 discovered, 4 attached, 0 exited before attach

● Collected 537 sample records in 5.4s
● Writing to profile.svg...
● Wrote profile to profile.svg
```

Check the summary line first: a process counted as "exited before attach" or "failed
to attach" has no profile. Then open the files. The flamegraph of the main process
shows it waiting in `multiprocessing`, and each worker's flamegraph shows the time
in `process_chunk`.

On Linux, Python 3.14 starts the workers through a helper process by default. The
summary then counts six processes: the four workers, that helper, and the
resource tracker of `multiprocessing`.

### One file for the whole tree

To combine all processes in a single profile, add `--merge` and choose the
`binary`, `gecko`, `speedscope`, `chrometrace`, or `pprof` format:

```bash
chronon run --subprocesses --merge -f speedscope -o tree.speedscope.json \
  -- python3 subprocess_demo.py
```

Load `tree.speedscope.json` in [Speedscope](#how-to-output-to-speedscope), whose
profile list has one entry per thread, labeled with its process. Chronon also keeps
the separate captures it merged, as binary profiles in
`tree.speedscope.json.chronon.d/`.

Linux perf capture (`--perf --subprocesses`) always writes a single file. The
kernel follows the children itself, so there are no child profilers and
`--poll-interval` does not apply.

### Output file naming

Chronon inserts the child's PID before the extension of the parent's output path:

| Parent output | Child PID | Child output |
|---------------|-----------|--------------|
| `profile.svg` | 45678 | `profile.45678.svg` |
| `out.gecko.json` | 45678 | `out.45678.gecko.json` |
| (default) | 45678 | `profile.45678.svg` |

### Poll interval

Chronon looks for new children every 500 ms, so it can miss a process that ends
sooner than that. If your workers are short-lived, check more often:

```bash
chronon run --subprocesses --poll-interval 100ms -- python3 parallel_etl.py
```

A shorter interval costs more CPU time in the profiler. A number without a unit
means milliseconds. While 100 child profilers are running, Chronon does not look for
new processes.

### Processes that are not Python

By default, Chronon skips processes in the tree that are not Python, and the
summary counts them as "never became Python". To profile every process, use
`--native-only`.

### Processes whose parent has exited

A launcher can start a worker and exit at once (`sh -c 'python3 worker.py &'`),
which leaves the worker without a parent inside the tree. Chronon still
recognizes it by the process group it inherited from the tree:

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 380 126" role="img" aria-labelledby="process-group-title process-group-desc">
  <title id="process-group-title">A worker that keeps its process group when its launcher exits</title>
  <desc id="process-group-desc">Your program starts sh, which starts worker.py, all in one process group. Then sh exits. The worker has no parent in the tree any more, but it is still in the group, and Chronon finds it.</desc>
  <rect class="fig-box fig-box--accent" x="4" y="4" width="372" height="118" rx="10"/>
  <text class="t-title t-accent t-start" x="18" y="28">PROCESS GROUP</text>
  <rect class="fig-box" x="18" y="60" width="104" height="40" rx="4"/>
  <text x="70" y="84.5">your program</text>
  <rect class="fig-box" x="262" y="60" width="100" height="40" rx="4"/>
  <text class="t-mono" x="312" y="84">worker.py</text>
  <rect class="fig-box fig-box--muted" x="156" y="60" width="72" height="40" rx="4"/>
  <text class="t-mono t-off" x="192" y="84">sh</text>
  <g class="fig-out-2">
    <path class="fig-line" d="M122 80 H154.5" marker-end="url(#arrow)"/>
    <rect class="fig-box" x="156" y="60" width="72" height="40" rx="4"/>
    <path class="fig-line" d="M228 80 H260.5" marker-end="url(#arrow)"/>
  </g>
  <text class="t-sm fig-in-2" x="192" y="50">exited</text>
  <g class="fig-in-4">
    <rect class="fig-ring" x="262" y="60" width="100" height="40" rx="4"/>
    <text class="t-accent" x="312" y="50">still found</text>
  </g>
</svg>
<figcaption>The launcher is gone, but its worker is still in the group, and Chronon finds it there.</figcaption>
</figure>

Three limits follow:

- If the worker also leaves the process group (`setsid`,
  `start_new_session=True`), Chronon misses it.
- If you attach with `--pid` to a process that shares its group with other
  commands, as in a script, a CI job, or a container entrypoint, Chronon can
  include unrelated processes from that group. A command that Chronon launches
  gets a process group of its own.
- With a Linux `ptrace_scope` of 1, Chronon usually finds the worker but cannot read
  it, because it is no longer a descendant. See
  [`ptrace_scope` and capabilities](#linux).

[Internals: Subprocess Tracking](../internals/subprocess-tracking.md) describes
how Chronon follows the tree.

---

## How to identify threads by name

Your profile has many worker threads, and you cannot tell them apart by their
numeric IDs. Give each thread a name in your program. On Linux, Chronon records
the names that the operating system knows, and Firefox Profiler, Speedscope, and
Perfetto display them.

For a small example, save this program as `named_threads.py`:

```python
import threading
import time

worker = threading.Thread(name="io-worker", target=time.sleep, args=(5,))
worker.start()
worker.join()
```

Run it with CPython 3.14 or newer, which passes `Thread.name` to the operating
system when a thread starts:

```bash
chronon run -f binary -o threads.bin -- python3.14 named_threads.py
chronon replay threads.bin -f gecko -o threads.gecko.json
```

Open `threads.gecko.json` in [Firefox Profiler](https://profiler.firefox.com/) and
find the `io-worker` track next to the main thread. The example keeps the default
wall mode because its worker only sleeps, and CPU mode and perf capture leave out
idle time.

[Older Python versions](https://docs.python.org/3.14/library/threading.html#threading.Thread.start)
do not pass the name on, so every thread carries the name of the process, such as
`python3.13`. Linux cuts names to 15 bytes, so put the part that differs first.

Chronon reads names from `/proc/<pid>/task/<tid>/comm` at most once per second and
can miss a name that changes more quickly. If a name is unavailable, the profile
shows the thread ID. Binary captures keep the names through replay and merge.

---

## How to label profiles and tell captures apart

You capture the same program many times, once per worker or once per night, and
need to know later which profile is which. Attach your own labels with `--label`:

```bash
chronon run --label rank=0 --label job=nightly \
    -f binary -o rank0.bin -- python3 train.py
```

A binary profile also records the host, user, PID, command line, and timestamp
without any flags. Other formats
[keep only part of this information](cli-reference.md#capture-metadata).

If a scheduler already sets the value, as Slurm does with `SLURM_PROCID`, take the
label from the target's environment with `--label-from-env`. `EXPERIMENT` keeps the
variable's name as the label, and `rank=SLURM_PROCID` renames it. Chronon skips
variables that the target does not have:

```bash
chronon run --label-from-env rank=SLURM_PROCID --label-from-env EXPERIMENT \
    -f binary -o worker.bin -- python3 train.py
```

If you repeat a key, the last value wins: `--label rank=0 --label rank=1` records
`rank=1`.

Labels are stored per process, so a merge preserves the labels from every rank:

```bash
chronon replay --merge rank0.bin rank1.bin -f binary -o merged.bin
```

To see what a profile recorded, replay it. `chronon replay` prints the metadata
first:

```bash
chronon replay rank0.bin -f binary -o rank0-inspected.bin
```

```
● Profile metadata
  ...
  Profiler: chronon 0.18.0
  Process: 40264
    Host: worker-07
    User: alice
    Command line: python3 train.py
    Label chronon.sample_interval_ns: 9999008.62
    Label job: nightly
    Label rank: 0
```

Chronon adds the `chronon.sample_interval_ns` label itself: it is the measured
time between samples. The command also writes a copy of the profile, which must
go to a regular file, so `-o /dev/null` does not work.

In the Python API, the same metadata is in `Profile.host`, `.user`, `.command_line`,
`.labels`, and `.processes`.

---

## How to send profiles to Pyroscope

You want the profiles of several services on one server, where you can browse them
by service and time. Chronon can upload samples to
[Grafana Pyroscope](https://grafana.com/docs/pyroscope/latest/) while it captures.
The application needs no instrumentation.

### Start a local server

For a local Docker session, start Pyroscope in a separate terminal:

```bash
docker run --rm --name chronon-pyroscope \
    -p 127.0.0.1:4040:4040 grafana/pyroscope:latest
```

The server answers with HTTP 503 while it starts. Wait until it is ready:

```bash
curl --fail --retry 120 --retry-connrefused --retry-delay 1 \
    http://127.0.0.1:4040/ready
```

Docker deletes this container and its profiles when you stop it. For a permanent
server and the Grafana configuration, see
[Get started with Pyroscope](https://grafana.com/docs/pyroscope/latest/get-started/).

### Capture and view a profile

Send CPU samples to the server under a service name:

```bash
chronon run --mode cpu -d 30s -f pyroscope \
  --pyroscope-base-url http://127.0.0.1:4040 \
  --pyroscope-service-name data-pipeline \
  --pyroscope-label environment=local \
  -- python3 pipeline.py
```

Chronon checks the server's `/ready` endpoint first and stops before profiling if
the check fails. At the end it confirms the upload:

```
● Flushing Pyroscope upload windows...
● Uploaded profile windows to Pyroscope at http://127.0.0.1:4040
```

Open the server at `http://127.0.0.1:4040`, or select its Pyroscope data source in
Grafana. Select `service_name=data-pipeline`, the `process_cpu` series, and the
capture time range. The flamegraph shows CPU time per function. Captures in the
default wall mode are in the `wall` series instead. Chronon uploads a window of
samples every 10 seconds, and the last one when the capture ends.

To retain a local capture too, repeat `--format`:

```bash
chronon run --mode cpu -d 30s -f binary -f pyroscope -o pipeline.bin \
  --pyroscope-base-url http://127.0.0.1:4040 \
  --pyroscope-service-name data-pipeline \
  -- python3 pipeline.py
chronon replay pipeline.bin -o pipeline.svg
```

Both outputs contain the same samples. You can combine Pyroscope with one local
format. With only `-f pyroscope`, Chronon creates no local file.

### Authentication and upload failures

For a remote server, pass its base URL. Put the credentials in Chronon's
environment, which keeps them out of the process list, in one of these variables:

- `CHRONON_PYROSCOPE_BASIC_AUTH=USER:PASSWORD`
- `CHRONON_PYROSCOPE_BEARER_TOKEN=TOKEN`

For a multi-tenant server, `--pyroscope-tenant-id` sets the `X-Scope-OrgID` header.

If profiles are missing on the server, check Chronon's warnings, the credentials,
and the time range you selected. Chronon retries failed uploads and keeps up to six
windows waiting. When that queue is full it drops the oldest window, so a server
that stays unreachable leaves a gap in the remote data. A local file written by the
same run is not affected. See
[Pyroscope options](cli-reference.md#pyroscope-options) for timeouts, retries, and
headers.

To connect profiles to traces, continue with
[OpenTelemetry spans](#how-to-link-pyroscope-profiles-to-opentelemetry-spans).

---

## How to link Pyroscope profiles to OpenTelemetry spans

A trace shows which request was slow, and you want to see the code that ran during
it. With `--otel-context`, Chronon adds the `trace_id` and `span_id` of the active
span to the samples it sends to Pyroscope. Grafana can then open the profile of a
single span from its trace in Tempo.

<figure class="chr-fig">
<svg viewBox="0 0 420 196" role="img" aria-labelledby="trace-and-profile-title trace-and-profile-desc">
  <title id="trace-and-profile-title">A trace and a profile joined by the span ID</title>
  <desc id="trace-and-profile-desc">Your program sends a trace to Tempo. Chronon reads the stacks and the span ID from your program and sends them to Pyroscope. Both servers have the same span ID, 4f2a.</desc>
  <rect class="fig-box" x="6" y="76" width="104" height="44" rx="4"/>
  <text x="58" y="102.5">your program</text>
  <path class="fig-line" d="M58 76 V42 H288.5" marker-end="url(#arrow)"/>
  <text class="t-sm" x="170" y="34">trace</text>
  <path class="fig-line" d="M58 120 V154 H172.5" marker-end="url(#arrow)"/>
  <text class="t-sm t-start" x="65" y="145">stacks + <tspan class="t-accent">span ID</tspan></text>
  <rect class="fig-box" x="174" y="136" width="76" height="36" rx="4"/>
  <text x="212" y="158.5">chronon</text>
  <path class="fig-line" d="M250 154 H288.5" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="290" y="6" width="124" height="72" rx="6"/>
  <text x="352" y="28">Tempo</text>
  <rect class="fig-box fig-box--accent" x="304" y="40" width="96" height="28" rx="14"/>
  <text class="t-mono" x="352" y="58">span 4f2a</text>
  <path class="fig-line fig-line--accent" d="M352 78 V118"/>
  <text class="t-accent t-start" x="361" y="102">same</text>
  <rect class="fig-box" x="290" y="118" width="124" height="72" rx="6"/>
  <rect class="fig-box fig-box--accent" x="304" y="128" width="96" height="28" rx="14"/>
  <text class="t-mono" x="352" y="146">span 4f2a</text>
  <text x="352" y="177">Pyroscope</text>
</svg>
<figcaption>The trace and the stacks go to two servers. The span ID on both joins them again.</figcaption>
</figure>

You need a [Pyroscope server](#how-to-send-profiles-to-pyroscope), Grafana with
Tempo, and an application that publishes its active span as described below. The
feature works on Linux, on x86-64 or AArch64 with glibc or musl.

### Prepare the application

Configure your OpenTelemetry SDK to export traces to Tempo. The SDK alone does not
tell other processes which span is active, so you also need an instrumentation
bridge: a library in your application that publishes the active span of each thread
in shared memory. Chronon only reads this data. It does not install the bridge or
export traces.

The bridge must publish an `OTEL_CTX` memory mapping, with process context version 2
and the `tlsdesc_v1_dev` or `tls_v1` thread schema. The thread-local
variable `otel_thread_ctx_v1` must point to a record of the thread's active span,
which the bridge updates whenever that span changes.

Grafana offers the link to a profile only on spans with the `pyroscope.profile.id`
attribute, which holds the span ID as 16 lowercase hexadecimal digits. An SDK span
processor can set it when each span starts:

```python
from opentelemetry.sdk.trace import SpanProcessor


class ProfileIdProcessor(SpanProcessor):
    def on_start(self, span, parent_context=None):
        span.set_attribute("pyroscope.profile.id", f"{span.context.span_id:016x}")


# Add this processor to your application's TracerProvider before it creates spans.
provider.add_span_processor(ProfileIdProcessor())
```

### Capture the profiles

Set the Pyroscope service name to the trace resource's `service.name` value:

```bash
chronon run --otel-context -f pyroscope \
  --pyroscope-base-url http://127.0.0.1:4040 \
  --pyroscope-service-name checkout \
  -- python3 app.py
```

For an active process, replace `-- python3 app.py` with `--pid 12345`.
To save a local profile too, add `-f pprof -o profile.pb.gz`.
Only the Pyroscope stream receives the span labels.

### Connect Tempo to Pyroscope in Grafana

Add Tempo and Pyroscope as data sources in Grafana.
In the Tempo data source, configure **Trace to profiles** with these values:

| Setting | Value |
|---------|-------|
| Data source | Your Pyroscope data source |
| Tag | Map `service.name` to `service_name` |
| Profile type for `--mode wall` or `--mode all` | `wall:wall:nanoseconds:wall:nanoseconds` |
| Profile type for `--mode cpu` | `process_cpu:cpu:nanoseconds:cpu:nanoseconds` |
| Profile type for `--mode gil` | `gil:gil:nanoseconds:gil:nanoseconds` |
| Profile type for `--mode exception` | `exception:exception:nanoseconds:exception:nanoseconds` |

For provisioned data sources, add this configuration to the Tempo data source.
Replace `pyroscope` with your Pyroscope data source UID:

```yaml
jsonData:
  tracesToProfiles:
    datasourceUid: pyroscope
    profileTypeId: "wall:wall:nanoseconds:wall:nanoseconds"
    tags:
      - key: service.name
        value: service_name
```

To see the result, open a trace in Grafana Explore, expand a span with the
`pyroscope.profile.id` attribute, and select **Profiles for this span**.
Grafana also shows an embedded flamegraph when profile data is available.
See
[Grafana's trace-to-profiles guide](https://grafana.com/docs/grafana/latest/datasources/tempo/configure-tempo-data-source/configure-trace-to-profiles/)
for more configuration options.

### Capture behavior and missing profiles

If the link to the profile is missing, check the span's `pyroscope.profile.id`
attribute and the Tempo data source configuration. If the linked profile is empty,
check the bridge, the service name, the profile type, and the time range. A short
span can also start and finish between two samples, which leaves it without a
profile.

Samples taken outside a span have no span labels. Neither do samples taken before
the bridge starts, because Chronon looks for the published data once per second until
it finds it. Missing or invalid data does not stop the capture. On AArch64, Chronon
also leaves the labels out if it cannot identify the thread layout of the target's
libc.

By default the target keeps running while Chronon reads it, so a span can change
between the read of the span and the read of the stack. A sample at a span boundary
can then carry the wrong span. If that matters to you, add `--blocking`, which
stops the thread for both reads.

<figure class="chr-fig">
<svg viewBox="0 0 360 240" role="img" aria-labelledby="span-and-stack-title span-and-stack-desc">
  <title id="span-and-stack-title">A sample with the span of one request and the stack of the next</title>
  <desc id="span-and-stack-desc">Time runs to the right. The thread runs charge in span 4f2a, then refund in span 81c0. Chronon reads the span before the change and the stack after it, so the sample joins span 4f2a with refund.</desc>
  <text class="t-title t-start" x="10" y="28">SPAN</text>
  <rect class="fig-box fig-box--accent" x="76" y="8" width="134" height="32" rx="4"/>
  <text class="t-mono" x="143" y="28">4f2a</text>
  <rect class="fig-box" x="214" y="8" width="136" height="32" rx="4"/>
  <text class="t-mono" x="282" y="28">81c0</text>
  <text class="t-title t-start" x="10" y="110">SAMPLE</text>
  <rect class="fig-box fig-box--accent" x="136" y="88" width="76" height="36" rx="4"/>
  <text class="t-mono" x="174" y="110">4f2a</text>
  <rect class="fig-box fig-box--accent" x="212" y="88" width="76" height="36" rx="4"/>
  <text class="t-mono" x="250" y="110">refund</text>
  <text class="t-title t-start" x="10" y="192">STACK</text>
  <rect class="fig-box" x="76" y="172" width="134" height="32" rx="4"/>
  <text class="t-mono" x="143" y="192">charge</text>
  <rect class="fig-box fig-box--accent" x="214" y="172" width="136" height="32" rx="4"/>
  <text class="t-mono" x="282" y="192">refund</text>
  <path class="fig-line fig-line--accent" d="M174 40 V86.5" marker-end="url(#arrow-accent)"/>
  <path class="fig-line fig-line--accent" d="M250 172 V125.5" marker-end="url(#arrow-accent)"/>
  <text class="t-sm t-end" x="164" y="66">first read</text>
  <text class="t-sm t-start" x="260" y="154">second read</text>
  <text class="t-sm t-start" x="76" y="232">time</text>
  <path class="fig-line" d="M106 228 H349.1" marker-end="url(#arrow)"/>
</svg>
<figcaption>The thread moves to the next span between the two reads, so <code>refund</code> is counted in span <code>4f2a</code>, where only <code>charge</code> ran.</figcaption>
</figure>

`--otel-context` cannot be combined with `--perf` or `--native-only`.

---

## How to analyze a core dump

A Python process crashed, and the operating system saved its memory in a core
dump. Chronon can read the stacks from that file, with function names, source
files, and line numbers, as if the process were still there.

This feature is available on **Linux only**.

=== "Quick core triage"

    ```bash
    chronon dump --core /path/to/core
    ```

=== "Hybrid Python + native crash analysis"

    ```bash
    chronon dump --core /path/to/core --native
    ```

Start with the first command, which shows what each thread was running in Python.
If the crash happened inside an extension or a C library, use `--native`. This is
the result for a program that passed a null pointer to `ctypes.string_at()`, with
the path of the C source file shortened:

```
● Stack dump for core file /tmp/core.12345
  Command line: python3 crash.py

  Interpreter #0

    ◎ Thread 12345 GIL
      Frame 0  _strlen_evex (strlen-evex-base.S:81:1) [libc.so.6 +0x1aac5c]

      Frame 1  string_at @ /usr/lib/python3.14/ctypes/__init__.py:624:12
          > 624 |     return _string_at(ptr, size)

      Frame 2  read_name @ /srv/app/crash.py:4:12
          >  4 |     return ctypes.string_at(address)

      Frame 3  <module> @ /srv/app/crash.py:6:1
          >  6 | read_name(0)
```

Read it from the top. The program crashed in the C function `strlen`, and the first
frame from your own code, `read_name` at line 4, made the call that led there. Add
`--locals` to see the [values of local variables](#how-to-inspect-local-variables),
here the `address` that was passed.

### Enabling core dumps on your system

If a crash leaves no core file, the system probably limits its size or hands it to
a crash reporter. To write core dumps to files instead:

```bash
# Remove the core file size limit
ulimit -c unlimited

# Configure where core dumps are written
echo "/tmp/core.%p" | sudo tee /proc/sys/kernel/core_pattern
```

The next program that crashes in this shell writes `/tmp/core.<PID>`. The
`core_pattern` setting affects the whole machine until the next boot.

If `core_pattern` names `systemd-coredump`, the system keeps the dumps itself. Extract
one with `coredumpctl dump 12345 -o core.12345`.

### Capturing a core from a running process

You do not have to wait for a crash. Use `gcore`, which comes with GDB, to capture
process memory without terminating the target:

```bash
gcore -o /tmp/core 12345
```

This creates `/tmp/core.12345`. The target is stopped while `gcore` writes the
file and then continues. See the
[GDB gcore manual](https://sourceware.org/gdb/current/onlinedocs/gdb.html/gcore-man.html).

### Library discovery for symbol resolution

To name the functions in native frames, Chronon must find the shared libraries that
the process had loaded. If native frames are missing or have no names, try the
other discovery methods:

```bash
chronon dump --core /path/to/core --native --lib-method auto        # default
chronon dump --core /path/to/core --native --lib-method rendezvous
chronon dump --core /path/to/core --native --lib-method nt-file
```

`rendezvous` follows `r_debug`, the dynamic linker's own list of loaded libraries.
`nt-file` reads the `NT_FILE` note, a list of mapped files stored in the core
file. `auto` tries `rendezvous` first and falls back to `nt-file`. Some core
files leave out the memory that `rendezvous` needs. For those, an explicit
`--lib-method rendezvous` stops with an error. Keep the run that names the most
frames.

### Practical considerations

Analyze the core file on the machine that wrote it, or on one with the same
Python binary and shared libraries. If you move a core file to another machine,
copy those files as well.

Python frames need no debug symbols, because their names come from the
interpreter's own data. Native frames do: without symbols, they show only a
module and an offset or a generated name. See
[How to set up debug symbols](#how-to-set-up-debug-symbols).

A core file can be as large as the memory the process uses, which for a
data-heavy process means several gigabytes. Check the free disk space before you
run `gcore`.

---

## How to output to Firefox Profiler

You want to see how the program behaves over time, thread by thread. Capture in
the Gecko format, which Firefox Profiler reads:

```bash
chronon run --format gecko -o profile.gecko.json -- python3 pipeline.py
```

```
● Collected 200 sample records in 2.0s
● Writing to profile.gecko.json...
● Wrote profile to profile.gecko.json
  Open at: https://profiler.firefox.com/
```

Open [profiler.firefox.com](https://profiler.firefox.com/) in your browser and load
the JSON file. The page processes the file in the browser, so your data stays on
your machine unless you choose to upload it.

Each thread has its own timeline, with markers that show when it held the GIL, ran
on a CPU, or collected garbage. Drag across the timeline to select a time range.
The call tree and the flamegraph then show only that part of the capture.

The sample counts of a selection can be off. Chronon stores a run of identical
samples as two points, at its first and last timestamps, and splits the
count between them. A selection with only one of these points can overcount or
undercount the run. A selection strictly between them counts no samples from it.

<figure class="chr-fig">
<svg viewBox="0 0 360 150" role="img" aria-labelledby="firefox-selections-title firefox-selections-desc">
  <title id="firefox-selections-title">Two selections in one second of sleep</title>
  <desc id="firefox-selections-desc">A thread sleeps for one second and Chronon takes 100 identical samples. The file has two points, 50 at the start and 50 at the end. A selection at the start spans 10 samples and counts 50. A selection in the middle spans 40 and counts none.</desc>
  <rect class="fig-box fig-box--accent" x="74" y="22" width="35" height="82" rx="4"/>
  <rect class="fig-box fig-box--accent" x="160.7" y="22" width="104" height="82" rx="4"/>
  <text class="t-title t-start" x="10" y="46">TAKEN</text>
  <path class="fig-line" d="M84 32 V52 M86.6 32 V52 M89.2 32 V52 M91.8 32 V52 M94.4 32 V52 M97 32 V52 M99.6 32 V52 M102.2 32 V52 M104.8 32 V52 M107.4 32 V52 M110 32 V52 M112.6 32 V52 M115.2 32 V52 M117.8 32 V52 M120.4 32 V52 M123 32 V52 M125.6 32 V52 M128.2 32 V52 M130.8 32 V52 M133.4 32 V52 M136 32 V52 M138.6 32 V52 M141.2 32 V52 M143.8 32 V52 M146.4 32 V52 M149 32 V52 M151.6 32 V52 M154.2 32 V52 M156.8 32 V52 M159.4 32 V52 M162 32 V52 M164.6 32 V52 M167.2 32 V52 M169.8 32 V52 M172.4 32 V52 M175 32 V52 M177.6 32 V52 M180.2 32 V52 M182.8 32 V52 M185.4 32 V52 M188 32 V52 M190.6 32 V52 M193.2 32 V52 M195.8 32 V52 M198.4 32 V52 M201 32 V52 M203.6 32 V52 M206.2 32 V52 M208.8 32 V52 M211.4 32 V52 M214 32 V52 M216.6 32 V52 M219.2 32 V52 M221.8 32 V52 M224.4 32 V52 M227 32 V52 M229.6 32 V52 M232.2 32 V52 M234.8 32 V52 M237.4 32 V52 M240 32 V52 M242.6 32 V52 M245.2 32 V52 M247.8 32 V52 M250.4 32 V52 M253 32 V52 M255.6 32 V52 M258.2 32 V52 M260.8 32 V52 M263.4 32 V52 M266 32 V52 M268.6 32 V52 M271.2 32 V52 M273.8 32 V52 M276.4 32 V52 M279 32 V52 M281.6 32 V52 M284.2 32 V52 M286.8 32 V52 M289.4 32 V52 M292 32 V52 M294.6 32 V52 M297.2 32 V52 M299.8 32 V52 M302.4 32 V52 M305 32 V52 M307.6 32 V52 M310.2 32 V52 M312.8 32 V52 M315.4 32 V52 M318 32 V52 M320.6 32 V52 M323.2 32 V52 M325.8 32 V52 M328.4 32 V52 M331 32 V52 M333.6 32 V52 M336.2 32 V52 M338.8 32 V52 M341.4 32 V52"/>
  <text class="t-title t-start" x="10" y="87">STORED</text>
  <circle class="fig-dot" cx="84" cy="83" r="6"/>
  <circle class="fig-dot" cx="341.4" cy="83" r="6"/>
  <text class="t-mono t-end" x="329.4" y="87">50</text>
  <text class="t-mono t-start" x="118" y="87">50</text>
  <text class="t-sm" x="91.5" y="124">10 taken</text>
  <text class="t-accent" x="91.5" y="142">counts 50</text>
  <text class="t-sm" x="212.7" y="124">40 taken</text>
  <text class="t-accent" x="212.7" y="142">counts 0</text>
  <text class="t-accent" x="212.7" y="14">selection</text>
  <text class="t-accent" x="91.5" y="14">selection</text>
</svg>
<figcaption>One second in <code>time.sleep()</code>: 100 samples become two points of 50. Only the points inside a selection count.</figcaption>
</figure>

With the default sampler, omit `--mode` or use `--mode wall` for Gecko output,
because the GIL, CPU, and GC markers need the full state of every thread.
On Linux, `--perf` records CPU time only and does not accept `--mode`.

!!! tip

    For a smaller file, add `--gecko-skip-idle`. It leaves out stack samples that
    have neither the GIL flag nor the on-CPU flag, and keeps the thread-state markers.

---

## How to output to Speedscope

You want to know who calls an expensive function and what it calls in turn.
Speedscope answers this in its Sandwich view:

```bash
chronon run --format speedscope -o profile.speedscope.json \
    -- python3 pipeline.py
```

Load the file at [speedscope.app](https://www.speedscope.app/), which processes it
in your browser, or install Speedscope locally.

Speedscope offers three views:

- **Time Order** shows the stacks in the order they happened, so phases stand out.
- **Left Heavy** groups identical stacks and puts the heaviest first.
- **Sandwich** shows the callers and callees of the function you select.

<figure class="chr-fig">
<svg viewBox="0 0 420 304" role="img" aria-labelledby="sandwich-title sandwich-desc">
  <title id="sandwich-title">The Sandwich view of a function with two callers</title>
  <desc id="sandwich-desc">In Left Heavy, parse appears twice, once under load and once under check. In Sandwich, with parse selected, it is one wide bar with its callee decode below it. Above it are its callers load and check, each with its own main on top.</desc>
  <text class="t-title t-start" x="10" y="16">LEFT HEAVY</text>
  <rect class="fig-box" x="10" y="26" width="340" height="26" rx="4"/>
  <text class="t-mono" x="180" y="43">main</text>
  <rect class="fig-box" x="10" y="55" width="225" height="26" rx="4"/>
  <text class="t-mono" x="122.5" y="72">load</text>
  <rect class="fig-box" x="238" y="55" width="112" height="26" rx="4"/>
  <text class="t-mono" x="294" y="72">check</text>
  <rect class="fig-box fig-box--accent" x="10" y="84" width="160" height="26" rx="4"/>
  <text class="t-mono" x="90" y="101">parse</text>
  <rect class="fig-box" x="173" y="84" width="62" height="26" rx="4"/>
  <text class="t-mono" x="204" y="101">read</text>
  <rect class="fig-box fig-box--accent" x="238" y="84" width="112" height="26" rx="4"/>
  <text class="t-mono" x="294" y="101">parse</text>
  <rect class="fig-box" x="10" y="113" width="112" height="26" rx="4"/>
  <text class="t-mono" x="66" y="130">decode</text>
  <rect class="fig-box" x="238" y="113" width="78" height="26" rx="4"/>
  <text class="t-mono" x="277" y="130">decode</text>
  <text class="t-title t-start" x="10" y="176">SANDWICH</text>
  <rect class="fig-box" x="10" y="186" width="199" height="26" rx="4"/>
  <text class="t-mono" x="109.5" y="203">main</text>
  <rect class="fig-box" x="212" y="186" width="138" height="26" rx="4"/>
  <text class="t-mono" x="281" y="203">main</text>
  <rect class="fig-box" x="10" y="215" width="199" height="26" rx="4"/>
  <text class="t-mono" x="109.5" y="232">load</text>
  <rect class="fig-box" x="212" y="215" width="138" height="26" rx="4"/>
  <text class="t-mono" x="281" y="232">check</text>
  <rect class="fig-box fig-box--accent" x="10" y="244" width="340" height="26" rx="4"/>
  <text class="t-mono" x="180" y="261">parse</text>
  <rect class="fig-box" x="10" y="273" width="238" height="26" rx="4"/>
  <text class="t-mono" x="129" y="290">decode</text>
  <text class="t-sm t-start" x="360" y="217">callers</text>
  <text class="t-accent t-start" x="360" y="261">selected</text>
  <text class="t-sm t-start" x="360" y="290">callees</text>
</svg>
<figcaption>Sandwich joins every call to <code>parse</code> into one bar, with its callers above and its callees below.</figcaption>
</figure>

---

## How to analyze profiles with pprof

You want to inspect hot functions with `go tool pprof`, or with another tool that
reads its format. Write the profile as a gzip-compressed pprof file:

```bash
chronon run --mode cpu --format pprof -o profile.pb.gz -- python3 pipeline.py
```

With Go installed, inspect hot functions in the terminal:

```bash
go tool pprof -top profile.pb.gz
```

For the browser interface's graph view, also install Graphviz so `dot` is on `PATH`.
See the [pprof prerequisites](https://github.com/google/pprof#building-pprof).
Start a local viewer:

```bash
go tool pprof -http=127.0.0.1:8080 profile.pb.gz
```

By default pprof shows time, which Chronon estimates from the number of samples and
the measured interval between them. The value is named after the mode: `cpu` for CPU
captures and `wall` for wall captures. To see the sample counts instead, select
`samples`:

```bash
go tool pprof -sample_index=samples -top profile.pb.gz
```

You can also convert a binary capture or merge several captures:

```bash
chronon replay profile.bin -f pprof -o replay.pb.gz
chronon replay rank0.bin rank1.bin --merge -f pprof -o merged.pb.gz
```

Replay names the time `wall` even if the capture used CPU mode, although the samples
are the same. If you need the `cpu` name, capture directly with
`--mode cpu -f pprof`. Linux perf capture also supports `-f pprof`.

A local pprof file adds up identical stacks from all threads and processes, and it
leaves out process IDs, thread IDs, status flags, and labels. To see threads or
changes over time, keep a [binary capture](#how-to-capture-binary-profiles-for-later-analysis)
and convert it for Firefox Profiler or Speedscope.

---

## How to capture binary profiles for later analysis

You want to capture in production now and decide later how to look at the data. A
binary capture is compact, spares the profiler the work of building a
visualization, and converts to every other local format:

```bash
chronon run --mode all --format binary -o profile.bin -- python3 pipeline.py
```

`--mode all` records whether each thread was on a CPU. The default wall mode leaves
that out and replay cannot recover it, so use `all` if you might want the CPU
markers in Firefox Profiler.

Convert the capture with `chronon replay`, as often as you like:

```bash
# Render the same capture into multiple visualizations
chronon replay profile.bin -o profile.svg
chronon replay profile.bin --format gecko       -o profile.gecko.json
chronon replay profile.bin --format speedscope  -o profile.speedscope.json
chronon replay profile.bin --format stackcollapse -o profile.folded
```

If several modules share a filename, pass `--full-filenames` to keep full paths in
the output. Replay sends its progress to stderr and the profile's metadata to
stdout. Captures are compressed with zstd. To turn that off, pass
`--binary-compression false` when you capture.

To query hot frames and time ranges as JSON, see [LLM Support](llm-support.md).

### Binary format compatibility

The current CLI and Python API read only version 5 of the binary format and reject
older versions, such as 3 and 4. The format has its own version number, separate from
the Chronon release and from the Python version of the target.

If you archive captures, note which Chronon release wrote them. No newer release
converts an old format, so export such a capture with the release that created it:

```bash
/path/to/original/chronon replay old-profile.bin \
    -f speedscope -o old-profile.speedscope.json
```

For the current layout, see [Binary Profile Format](../internals/binary-format.md).

---

## How to profile an application in a container

Your Python application runs in a Linux container, such as a Docker container or a
Kubernetes pod. You can profile it from the host, which needs no change to the
image, or run Chronon inside the container. The PID to pass depends on which of the
two you choose:

<figure class="chr-fig">
<svg viewBox="0 0 420 228" role="img" aria-labelledby="container-pids-title container-pids-desc">
  <title id="container-pids-title">One process with a PID on the host and another in the container</title>
  <desc id="container-pids-desc">The process python app.py runs in a container. Chronon on the host reaches it as PID 12345. Chronon in the container reaches the same process as PID 7.</desc>
  <rect class="fig-panel" x="4" y="6" width="412" height="216" rx="10"/>
  <text class="t-title t-start" x="20" y="32">HOST</text>
  <rect class="fig-box" x="20" y="44" width="380" height="104" rx="8"/>
  <text class="t-title t-start" x="36" y="70">CONTAINER</text>
  <rect class="fig-box fig-box--accent" x="36" y="84" width="128" height="46" rx="6"/>
  <text class="t-mono" x="100" y="111">python app.py</text>
  <rect class="fig-box" x="224" y="84" width="160" height="46" rx="4"/>
  <text class="t-mono" x="304" y="111">chronon run --pid 7</text>
  <rect class="fig-box" x="100" y="170" width="200" height="34" rx="4"/>
  <path class="fig-line" d="M68 130 V187 H98.5" marker-end="url(#arrow)"/>
  <text class="t-mono" x="200" y="191">chronon run --pid 12345</text>
  <path class="fig-line" d="M164 107 H222.5" marker-end="url(#arrow)"/>
  <text class="t-accent" x="194" y="99">PID 7</text>
  <text class="t-accent t-start" x="80" y="164">PID 12345</text>
</svg>
<figcaption>One process, two PIDs. Each Chronon needs the number that is valid on its own side.</figcaption>
</figure>

### Capture from the Linux host

List the processes in a local Docker container named `my-app`:

```bash
docker top my-app -eo pid,comm,args
```

The first process is often a shell or a supervisor, so pick the one that runs Python.
The list shows host PIDs. Use that PID in place of `12345`:

```bash
sudo chronon run --pid 12345 --duration 30s -f binary -o container.bin
sudo chronon dump --pid 12345 --locals
```

Run them on the Linux host itself. A remote Docker client, or Docker Desktop on
macOS, cannot see the container's processes.

Chronon reads the executable, the libraries, and the source files through the
container's own filesystem, so you do not have to copy anything to the host. Stack
dumps show source lines only if the source files exist in the container. Thread IDs
in the output are those of the host.

### Capture inside a container

Add Chronon to the image of your application, for example in its Dockerfile:

```dockerfile
RUN python3 -m pip install chronon-profiler
```

The wheels need glibc 2.34 or later. For Alpine and other musl images, copy in the
[static musl binary](https://github.com/hudson-trading/chronon#supported-platforms)
for the container's architecture instead, or
[build from source](https://github.com/hudson-trading/chronon#build-from-source).

Then start the application under Chronon. Here the image is called
`my-app-with-chronon`, and `app.py` is in the current directory:

```bash
docker run --rm --cap-add SYS_PTRACE \
  -v "$PWD":/work -w /work my-app-with-chronon \
  chronon run -f binary -o container.bin -- python app.py
```

The mounted directory keeps `container.bin` after the container exits. Convert it on
the host with `chronon replay container.bin -o container.svg`.

To profile an application that already runs in the container, use `docker exec` to
start Chronon there, with `--pid` and the PID inside the container.

Current Docker versions allow `chronon run -- command` without `SYS_PTRACE`. You
need the capability when the target runs as a different user, or when the host's
`ptrace_scope` blocks `--pid`. If access is still denied, look for a custom seccomp
profile that blocks `ptrace` or `process_vm_readv`, a user namespace, or a restricted
`/proc`.
See
[Docker capabilities](https://docs.docker.com/engine/containers/run/#runtime-privilege-and-linux-capabilities)
and [seccomp profiles](https://docs.docker.com/engine/security/seccomp/).

In Kubernetes, add the capability under `securityContext.capabilities.add` in the
container's specification.

For `--perf`, add `--cap-add PERFMON`. Docker's default seccomp profile blocks perf
events without it, whatever the value of `kernel.perf_event_paranoid`. If the
target runs as another user, also add `--cap-add SYS_PTRACE`.
See [Platform permissions](#how-to-set-up-platform-permissions) for the other
requirements of perf capture.

---

## How to set up platform permissions

Chronon says that the operating system denied access to the target. It has to read
the memory of another process, which most systems restrict.

### Linux: `ptrace_scope` and capabilities {#linux}

Chronon reads the target's memory with `process_vm_readv`. With `--native`,
`--native-only`, or `--blocking`, it also uses `ptrace` to stop threads. Both need
ptrace access. Many distributions set the kernel's Yama `ptrace_scope` to 1, which
gives a process that access only to its own descendants:

- `chronon run -- command` works, because Chronon starts the target itself.
- `--pid` usually does not work.
- `--subprocesses` works, except together with `--blocking`, `--native`,
  `--native-only`, or `--syscalls`.

<figure class="chr-fig">
<svg viewBox="0 0 360 172" role="img" aria-labelledby="ptrace-scope-title ptrace-scope-desc">
  <title id="ptrace-scope-title">Which process Chronon may read when ptrace_scope is 1</title>
  <desc id="ptrace-scope-desc">With chronon run and a command, Chronon starts the target, and access is allowed. With --pid, the shell started both Chronon and the target, and access is refused.</desc>
  <text class="t-title t-accent t-start" x="10" y="16">ALLOWED</text>
  <text class="t-mono t-start" x="10" y="36">run -- command</text>
  <text class="t-title t-start" x="190" y="16">REFUSED</text>
  <text class="t-mono t-start" x="190" y="36">run --pid 12345</text>
  <rect class="fig-box" x="10" y="50" width="120" height="34" rx="4"/>
  <text class="t-sm" x="70" y="71">chronon</text>
  <path class="fig-line fig-line--accent" d="M70 84 V130.5" marker-end="url(#arrow-accent)"/>
  <text class="t-sm t-start" x="82" y="108">starts</text>
  <rect class="fig-box fig-box--accent" x="10" y="132" width="120" height="34" rx="4"/>
  <text x="70" y="153.5">target</text>
  <rect class="fig-box" x="210" y="50" width="120" height="34" rx="4"/>
  <text class="t-sm" x="270" y="71">shell</text>
  <text class="t-sm t-start" x="280" y="98">starts</text>
  <rect class="fig-box" x="190" y="132" width="76" height="34" rx="4"/>
  <text class="t-sm" x="228" y="153">chronon</text>
  <rect class="fig-box" x="274" y="132" width="76" height="34" rx="4"/>
  <text class="t-sm" x="312" y="153">target</text>
  <path class="fig-line" d="M270 84 V104 H228 V130.5" marker-end="url(#arrow)"/>
  <path class="fig-line" d="M270 104 H312 V130.5" marker-end="url(#arrow)"/>
</svg>
<figcaption>Chronon may read a target that it started, but not one that the shell started.</figcaption>
</figure>

With `--subprocesses`, a second Chronon process, the child profiler, watches each worker.
It can read the worker's memory, because the first Chronon process opens it and passes it on.
The worker is not its descendant, so options that stop threads, such as `--native`, fail:

<figure class="chr-fig">
<svg viewBox="0 0 370 234" role="img" aria-labelledby="child-profiler-title child-profiler-desc">
  <title id="child-profiler-title">What a child profiler may do to the worker it watches</title>
  <desc id="child-profiler-desc">Chronon starts your program and a child profiler. Your program starts the worker. The child profiler did not start the worker. It reads the memory of the worker, but it may not stop its threads.</desc>
  <rect class="fig-box" x="10" y="8" width="110" height="36" rx="4"/>
  <text x="65" y="30.5">chronon</text>
  <path class="fig-line" d="M65 44 V78.5" marker-end="url(#arrow)"/>
  <text class="t-sm t-start" x="76" y="63">starts</text>
  <rect class="fig-box" x="10" y="80" width="110" height="36" rx="4"/>
  <text x="65" y="102.5">your program</text>
  <path class="fig-line" d="M65 116 V150.5" marker-end="url(#arrow)"/>
  <text class="t-sm t-start" x="76" y="135">starts</text>
  <rect class="fig-box" x="10" y="152" width="110" height="70" rx="4"/>
  <text x="65" y="191.5">worker</text>
  <path class="fig-line" d="M120 26 H305 V150.5" marker-end="url(#arrow)"/>
  <text class="t-sm" x="212" y="18">starts</text>
  <rect class="fig-box" x="250" y="152" width="110" height="70" rx="4"/>
  <text x="305" y="191.5">child profiler</text>
  <text class="t-accent" x="185" y="161">reads memory</text>
  <path class="fig-line fig-line--accent" d="M250 172 H121.5" marker-end="url(#arrow-accent)"/>
  <path class="fig-line fig-line--dash" d="M250 202 H121.5" marker-end="url(#arrow)"/>
  <path class="fig-line fig-line--cross" d="M178 195 L192 209 M192 195 L178 209"/>
  <text class="t-warn" x="185" y="227">stops threads</text>
</svg>
<figcaption>The child profiler did not start the worker. It can read it, but it may not stop it.</figcaption>
</figure>

The quickest fix is to relax the ptrace scope for the current boot:

```bash
echo 0 | sudo tee /proc/sys/kernel/yama/ptrace_scope
```

This allows any process to trace any other process owned by the same
user. On shared systems where this is too permissive, grant
`CAP_SYS_PTRACE` to the Chronon binary instead:

```bash
sudo setcap cap_sys_ptrace=ep $(which chronon)
```

This applies to the `chronon` command only. The Python API runs in your Python
process and does not get the capability.

You can also run Chronon as root. If `sudo` cannot find the command, because it is
installed in a virtual environment, use `sudo "$(which chronon)"`. In a container,
root also needs `CAP_SYS_PTRACE` to read processes of other users. A `ptrace_scope`
of 3 blocks root too, and only a reboot can lower it.

Perf mode (`chronon run --perf`) uses Linux perf events, needs Linux 6.0 or newer,
and has its own limits. With `kernel.perf_event_paranoid` at 2, the upstream default,
you can record the user-space frames of your own processes. Kernel frames need a value
of 1 or lower, `CAP_PERFMON`, or root. Some distributions use a stricter default that
blocks perf events for ordinary users.

Chronon also pins memory for its ring buffers. If they do not fit in the budget of an
ordinary user, it uses smaller ones, which lose samples more easily. If even those do
not fit, raise `kernel.perf_event_mlock_kb` or lower `--native-stack-size`.

If the kernel refuses only kernel stacks, Chronon warns and records user-space
stacks. Pass `--kernel false` to skip the request.
[Kernel frames](../internals/perf-mode.md#kernel-frames) lists what each
`perf_event_paranoid` level allows.

### macOS: `sudo` and entitlements {#macos}

Chronon reaches the target through `task_for_pid()`, which requires root or a Chronon
binary signed with the `com.apple.security.cs.debugger` entitlement. Try `sudo` first:

```bash
sudo chronon run --pid 12345
```

System Integrity Protection blocks access to Apple's own Python,
`/usr/bin/python3`, even with `sudo`. Install Python from python.org, Homebrew, or
pyenv, and profile that one.

Stop a native capture with Ctrl+C or `SIGTERM`, never with `SIGKILL`. Chronon suspends
threads while it reads their native stacks, and macOS does not resume them if Chronon
is killed at that moment, so the target can stay frozen.

---

## How to use the control channel for runtime commands

A long capture is running, and you want to look at the data so far, or skip a phase
that does not interest you. Start the capture with `--control`, and Chronon accepts
commands from other processes while it profiles.

### Fire-and-forget with FIFOs

A named pipe (FIFO) is the simplest option, because any shell can write to it.
Chronon reports the result in its own terminal and sends no reply:

```bash
chronon run --control fifo:/tmp/chronon-ctl -- python3 app.py
```

From another terminal:

```bash
# Take a snapshot (writes current data to a sequenced file)
echo snapshot > /tmp/chronon-ctl

# Pause collection (no samples until enable)
echo disable > /tmp/chronon-ctl

# Resume collection
echo enable > /tmp/chronon-ctl

# Stop profiling gracefully
echo stop > /tmp/chronon-ctl
```

The snapshots and the final profile all start at the beginning of the capture, and
none of them contains the pause. [Concepts](concepts.md#runtime-control-channel) has
a drawing of what each file holds.

If a script needs to know whether a command succeeded, use a socket.

### Request/response with Unix sockets

A Unix domain socket answers every command with one line:

```bash
chronon run --control unix:/tmp/chronon.sock -o /tmp/profile.svg \
    -- python3 app.py
```

From another terminal, send commands with `socat`, which you may have to install first:

```bash
printf 'snapshot\n' | socat - UNIX-CONNECT:/tmp/chronon.sock
# => ok snapshot /tmp/profile.001.svg

printf 'snapshot\n' | socat - UNIX-CONNECT:/tmp/chronon.sock
# => ok snapshot /tmp/profile.002.svg

printf 'stop\n' | socat - UNIX-CONNECT:/tmp/chronon.sock
# => ok stop
```

A reply is `ok <command> [detail]` on success and `err <command> <message>` on
failure. The path in a snapshot reply tells a script which file to read.

### Control channel permissions

To set explicit permissions on the FIFO or socket, add `--control-mode`:

```bash
chronon run --control unix:/tmp/chronon.sock --control-mode 0777 \
    -- python3 app.py
```

The mode is octal (`777` and `0777` are equivalent), from `0000` to `0777`,
and overrides the process umask.

### Supported commands

Both transports accept the four commands shown above: `snapshot`, `disable`, `enable`,
and `stop`. The [CLI Reference](cli-reference.md#control-channel-options) describes each
one.

With `--subprocesses`, one channel controls the whole process tree. Snapshots,
pause, and resume apply to every attached child profiler, and one that attaches
during a pause starts paused. The reply counts the child profilers that followed
the command, as in `ok disable +2 subprocess`, and says if some did not. `stop`
ends the whole session.

### Snapshot file naming

Chronon numbers the snapshots and puts the number before the extension of the output path:

| Output path | Snapshot 1 | Snapshot 2 |
|-------------|------------|------------|
| `profile.svg` | `profile.001.svg` | `profile.002.svg` |
| `out.gecko.json` | `out.001.gecko.json` | `out.002.gecko.json` |

With `--subprocesses`, each child profiler writes its own snapshot and adds the PID,
as in `profile.001.45678.svg`. With `--merge` as well, one snapshot file holds the
data of all processes.

---

## How to troubleshoot profiling failures

Chronon stopped with an error, or the profile is empty or incomplete. Find your
symptom below.

### Permission denied

This message, or "Operation not permitted", means that the operating system blocks
access to the target. [How to set up platform permissions](#how-to-set-up-platform-permissions)
has the fix, for normal sampling and for `--perf`.

### Chronon could not start the program

"Chronon couldn't start `<program>`." means that Chronon cannot execute the
target command. Fix the command path, the executable bit, or the environment.

### The target is not a Python interpreter

"The target process `<program>` is not a Python interpreter." can also appear for
a launcher script that starts Python late. Chronon waits 500 ms for Python to appear,
so give it more time, for example with `--startup-timeout 5s`. For a program that is
not Python, use [`--native-only`](#how-to-profile-a-non-python-binary).

### No supported Python runtime

"The target process did not expose a supported Python runtime." means that
Chronon found no Python runtime it can read. Check the target's version against
the [supported versions](concepts.md#python-version-compatibility). Upstream
CPython 3.12 is not among them. If you attached with `--pid` just after the process
started, Python may not have finished its startup, so try again. With `run --`,
Chronon waits for it.

### No samples or an empty flamegraph

A profile without samples often means that the target was idle. `--mode cpu`,
`--mode gil`, and `--perf` record nothing while it sleeps or waits, so retry in the
default wall mode, or capture for longer while the target is busy. With `--perf`,
the kernel can also record events whose stacks are then filtered out or cut short.
Add `--show-stats` to see this, and check
[Python perf support](#perf-capture-and-attachment) in the target. If you lowered
`--native-stack-size`, raise it again.

After a run without samples, check the date of the output file. Some formats,
including the default flamegraph, leave an older file at that path untouched.

### Many failed samples

Failed samples are typical of programs with deep recursion, rapid switches
between generators or coroutines, or heavy asyncio code. Run with `--show-stats` to
see the errors by kind. If `Incomplete walk` errors exceed a few percent, use
[blocking mode](#how-to-use-blocking-mode-for-consistent-stacks). For generators
and async code, use it even if the count is low.

### Debug messages

If nothing here matches, turn on debug messages, which follow the attach and the
capture step by step:

```bash
RUST_LOG=debug chronon run --pid 12345
```

If the messages do not explain the failure,
[open an issue on GitHub](https://github.com/hudson-trading/chronon/issues) and include
them.
