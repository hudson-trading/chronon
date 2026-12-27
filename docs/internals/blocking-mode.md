---
title: "Blocking vs Non-blocking Sampling"
description: "Why a stack can change while Chronon reads it, which torn stacks it detects, and when to use --blocking."
---

# Blocking vs Non-blocking Sampling

Chronon reads a call stack out of another process while that process is
running. This page explains what can go wrong during such a read, which problems
Chronon can detect, and what `--blocking` does about the rest. It is written for
users who have to choose between the two modes and for contributors who work on
the sampler.

A Python call stack is a chain of pointers. Chronon starts at
`ThreadState.current_frame`, follows `frame.previous` to the caller, and
repeats until the chain ends. The walk takes time, and the target can push or
pop frames before it finishes. The result is a **torn stack**: frames read at
different moments that never formed one call stack.

In the figure, `main` calls `load`, and when that returns, it calls `save`, whose
frame takes the same place in memory. Chronon reads one frame before the change and
the others after it. The newest frame is on top:

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 420 244" role="img" aria-labelledby="torn-stack-title torn-stack-desc">
  <title id="torn-stack-title">A torn stack</title>
  <desc id="torn-stack-desc">Three stacks side by side, newest frame on top. First, the program is in parse, called by load, called by main. Then it is in write, called by save, called by main. Chronon copied parse from the first stack, and save and main from the second. The copy shows save calling parse, which never happened.</desc>
  <text x="60" y="24">first</text>
  <text x="210" y="24">Chronon copies</text>
  <rect class="fig-box" x="4" y="44" width="112" height="42" rx="6"/>
  <text class="t-mono" x="60" y="70">parse</text>
  <rect class="fig-box" x="4" y="98" width="112" height="42" rx="6"/>
  <text class="t-mono" x="60" y="124">load</text>
  <rect class="fig-box" x="4" y="152" width="112" height="42" rx="6"/>
  <text class="t-mono" x="60" y="178">main</text>
  <rect class="fig-box fig-box--muted" x="154" y="44" width="112" height="42" rx="6"/>
  <rect class="fig-box fig-box--muted" x="154" y="98" width="112" height="42" rx="6"/>
  <rect class="fig-box fig-box--muted" x="154" y="152" width="112" height="42" rx="6"/>
  <path class="fig-line" d="M116 65 H152.5" marker-end="url(#arrow)"/>
  <g class="fig-in-2">
    <text x="360" y="24">then</text>
    <rect class="fig-box fig-box--accent" x="304" y="44" width="112" height="42" rx="6"/>
    <text class="t-mono" x="360" y="70">write</text>
    <rect class="fig-box fig-box--accent" x="304" y="98" width="112" height="42" rx="6"/>
    <text class="t-mono" x="360" y="124">save</text>
    <rect class="fig-box fig-box--accent" x="304" y="152" width="112" height="42" rx="6"/>
    <text class="t-mono" x="360" y="178">main</text>
    <path class="fig-line" d="M304 119 H267.5" marker-end="url(#arrow)"/>
    <path class="fig-line" d="M304 173 H267.5" marker-end="url(#arrow)"/>
  </g>
  <g class="fig-move-1" style="--x:150px"><g transform="translate(-150)">
      <rect class="fig-mask" x="154" y="44" width="112" height="42" rx="6"/>
      <rect class="fig-box" x="154" y="44" width="112" height="42" rx="6"/>
      <text class="t-mono" x="210" y="70">parse</text>
  </g></g>
  <g class="fig-in-2"><g class="fig-move-3" style="--x:-150px"><g transform="translate(150)">
        <rect class="fig-mask" x="154" y="98" width="112" height="42" rx="6"/>
        <rect class="fig-box fig-box--accent" x="154" y="98" width="112" height="42" rx="6"/>
        <text class="t-mono" x="210" y="124">save</text>
        <rect class="fig-mask" x="154" y="152" width="112" height="42" rx="6"/>
        <rect class="fig-box fig-box--accent" x="154" y="152" width="112" height="42" rx="6"/>
        <text class="t-mono" x="210" y="178">main</text>
  </g></g></g>
  <g class="fig-in-4">
    <path class="fig-line fig-line--warn" d="M146 95 L154 89 L162 95 L170 89 L178 95 L186 89 L194 95 L202 89 L210 95 L218 89 L226 95 L234 89 L242 95 L250 89 L258 95 L266 89 L274 95"/>
    <text class="t-warn" x="210" y="224">never existed</text>
  </g>
</svg>
<figcaption>Chronon copies <code>parse</code>, the program moves on to <code>save</code>, and the copy shows a call that never happened.</figcaption>
</figure>

This program makes torn stacks likely, because it does almost nothing except
call and return:

```python title="fib.py"
import time

def fib(n):
    return n if n < 2 else fib(n - 1) + fib(n - 2)

end = time.perf_counter() + 3
while time.perf_counter() < end:
    fib(15)
```

The following sections profile the program in both modes.

---

## Non-blocking mode (the default)

By default, Chronon copies frame data with `process_vm_readv` on Linux or
`mach_vm_read_overwrite` on macOS while the target keeps running. Chronon sends
no signal, stops no thread, and does not attach with ptrace, the Linux debugging
interface.

A walk fails if a frame or its code object cannot be read, or if the chain is
longer than 1,536 frames. On Python 3.15 and Chronon's patched 3.12 runtime, it
also fails if the chain ends anywhere except at the thread's base frame, which
CPython records as the bottom of the stack. After a failure, Chronon reads the
interpreter state again and restarts the walk, up to 8 times in total. If every
walk fails, Chronon records nothing for that thread in this sampling pass.

`--show-stats` counts these failures. With `fib.py`, a default run includes the
following lines:

```console
$ chronon run --show-stats -- python3.15 fib.py
...
● Collected 235 sample records over 300 iterations (0 errors, 0.0%) in 3.0s
...
Frame Chain:
  ● Incomplete walk:               65 (100.0% of errors, 27.66% of samples)
```

Chronon sampled 300 times and lost 65 stacks, about one in five, because the
chain changed under every attempt. (The 27.66% compares the losses with the 235
stacks that were recorded.) This is close to a worst case: the count depends on
how fast the target pushes and pops frames. A thread that blocks, or that stays
in one loop, rarely causes a failure.

!!! warning "Generators on Python 3.13 and 3.14"
    These versions do not publish the base frame. There, a chain that ends early
    looks complete, so Chronon records a stack without its outer callers
    and counts no error. Generators and coroutines are the usual cause, because
    CPython unlinks a generator's frame from its caller each time it yields. In
    a test program that spent its time in `sum(x for x in numbers(100))`, 1,934
    of 5,467 samples on Python 3.14 had lost their callers, and 125 showed
    `numbers` calling itself, which it never does. If functions
    appear at the root of a flamegraph where you expect `<module>` or your event
    loop, profile again with `--blocking`.

!!! warning "Generators on Python 3.15"
    Here, time can move from a generator to the function that consumes it. If the
    generator yields during the read, Chronon can record the stack from its caller
    down, and it counts no error. In a test program whose generator did about 0.15
    microseconds of work per item, a default run put 3,000 of 3,000 samples on the
    consumer. With `--blocking`, 2,751 of 3,000 were on the generator. At about 6
    microseconds per item, a fifth of the samples were on the wrong function, and at
    60 microseconds 1% to 2%. Coroutines that finish quickly are affected too.

[When reads fail](sampling-python.md#when-reads-fail) describes the checks and
the retry in detail.

---

## Blocking mode (`--blocking`)

With `--blocking`, Chronon stops a thread before it reads that thread's stack:

1. Stop the thread.
2. Read its Python frame chain.
3. Resume the thread.

A stopped thread cannot push or pop frames, so its stack cannot tear, on any
Python version. Chronon stops threads one at a time, and the others keep
running:

<figure class="chr-fig">
<svg viewBox="0 0 420 196" role="img" aria-labelledby="blocking-pass-title blocking-pass-desc">
  <title id="blocking-pass-title">One blocking pass over three threads</title>
  <desc id="blocking-pass-desc">A time line for each of three threads. Thread 1 stops and runs on, then thread 2, then thread 3. While one is stopped, the other two run.</desc>
  <text class="t-start" x="2" y="33.5">thread 1</text>
  <rect class="fig-box" x="70" y="12" width="346" height="34" rx="5"/>
  <rect class="fig-mask" x="126" y="12" width="78" height="34"/>
  <rect class="fig-box fig-box--accent" x="126" y="12" width="78" height="34"/>
  <text x="165" y="33.5">stopped</text>
  <text class="t-off" x="98" y="33.5">runs</text>
  <text class="t-off" x="310" y="33.5">runs</text>
  <text class="t-start" x="2" y="83.5">thread 2</text>
  <rect class="fig-box" x="70" y="62" width="346" height="34" rx="5"/>
  <rect class="fig-mask" x="204" y="62" width="78" height="34"/>
  <rect class="fig-box fig-box--accent" x="204" y="62" width="78" height="34"/>
  <text x="243" y="83.5">stopped</text>
  <text class="t-off" x="137" y="83.5">runs</text>
  <text class="t-off" x="349" y="83.5">runs</text>
  <text class="t-start" x="2" y="133.5">thread 3</text>
  <rect class="fig-box" x="70" y="112" width="346" height="34" rx="5"/>
  <rect class="fig-mask" x="282" y="112" width="78" height="34"/>
  <rect class="fig-box fig-box--accent" x="282" y="112" width="78" height="34"/>
  <text x="321" y="133.5">stopped</text>
  <text class="t-off" x="176" y="133.5">runs</text>
  <text class="t-off" x="388" y="133.5">runs</text>
  <path class="fig-line" d="M70 170 H415" marker-end="url(#arrow)"/>
  <text class="t-sm" x="243" y="189">time, not to scale</text>
</svg>
<figcaption>In one pass, each thread stops only while Chronon reads its own stack.</figcaption>
</figure>

The same program now loses no stacks:

```console
$ chronon run --blocking --show-stats -- python3.15 fib.py
...
● Collected 300 sample records over 301 iterations (0 errors, 0.0%) in 3.0s
...
  Target stopped % of runtime: 0.4%
  Estimated stop-induced slowdown: 0.4% slower (1.00x)
...
  ● Suspend control: 0.026 seconds (43.1% of work)
  ● Python unwind:   0.009 seconds (15.0% of work)
```

The last two lines show where the cost comes from. The stack reads took 9 ms in
total, about 30 microseconds each, and stopping and resuming the thread took about
90 microseconds each time. The second number depends on the machine, because each
stop waits for the kernel to schedule both processes. This run had idle cores
available. When other programs kept the same machine busy, `fib.py` was stopped for
10% to 19% of its runtime. Read `Target stopped % of runtime` for your own program
before you trust a blocking profile at a high rate.

On Linux, a thread that is already asleep needs no stop. Chronon reads its stack
and then checks the kernel's scheduling counters for that thread. If the
thread ran in the meantime, Chronon discards the read and stops the thread
properly. Programs with many idle threads therefore pay mostly for the busy
ones.

### How suspension works

The mechanism for suspending threads is platform-specific.

**On Linux**, Chronon uses **ptrace**. When profiling starts, it attaches to each
thread with `PTRACE_SEIZE`, which stops nothing. For each sample it requests a stop
with `PTRACE_INTERRUPT`, waits up to 1 ms for the thread to report it, reads the
stack, and resumes the thread with `PTRACE_CONT`. The target receives no signal at
any point.

A thread blocked inside the kernel may not stop within that 1 ms. The request
then stays pending: Chronon takes no Python frames from the thread, moves on,
and checks the same request in the next pass.

**On macOS**, Chronon suspends one thread at a time with `thread_suspend`, reads its
stack, and lets it continue with `thread_resume`.

`--native` stops threads in the same way.
[Controlling the target process](native-unwinding.md#controlling-the-target-process)
has the full account for both systems: the states of a traced thread, group stops,
and how Chronon finds new threads.

!!! info "Ptrace is shared state"
    On Linux, only one process can ptrace a thread at a time. When Chronon
    is using `--blocking`, `--native`, or `--native-only`, no other debugger or
    profiler can attach to the same threads. Non-blocking Python sampling does
    not use ptrace and has no such constraint.

---

## Interaction with `--native`

`--native` adds C, C++, and Rust frames to the Python stack. To find them,
Chronon must read the thread's CPU registers, which the kernel exposes only
for a stopped thread. `--native` therefore stops every sampled thread, with or
without `--blocking`. See
[Why we must stop the target](native-unwinding.md#why-we-must-stop-the-target).

Chronon uses that one stop for both stacks. It captures the registers and native
stack, reads the Python frames, and then resumes the thread. The two stacks
describe the same instant, which [Hybrid Merging](hybrid-merging.md) depends on.

| Flags | Python frames read from | Native stack | Thread stopped |
|-------|-------------------------|--------------|----------------|
| *(default)* | Running thread | Not captured | No |
| `--blocking` | Stopped or sleeping thread | Not captured | Yes, unless it is asleep (Linux) |
| `--native` | Stopped thread | Captured in the same stop | Yes |
| `--native --blocking` | Stopped thread | Captured in the same stop | Yes |
| `--native-only` | Not read | Captured | Yes |

`--blocking` still changes one case when `--native` is on. If Chronon cannot
stop a thread at all, for example because it has just exited, `--native` alone
records the Python frames without native ones. With `--blocking` added, Chronon
rejects the sample.

---

## Trade-offs

| | Non-blocking | `--blocking` |
|---|---|---|
| Effect on the target | Never stopped | Each running thread stops once per pass |
| Torn stacks | Retried, then dropped. Some go unnoticed, mostly in generators | Cannot occur |
| Cost | CPU time of the profiler only | Pauses in the target, which grow with the sample rate and the number of running threads |
| Access needed on Linux | Memory read | Memory read and ptrace |

For programs that spend their time in generators or async code, use `--blocking` on
every Python version, because the error count does not show what the default gets
wrong there. For other programs, start with the default and add `--show-stats`. If
no more than a few percent of the walks fail, keep it. Above that, the profile has a
bias as well as fewer samples, because the code that calls and returns fastest fails
most and is under-represented. Use `--blocking` then.

Functions that return in well under a microsecond can be under-represented even
when no walk fails. In a loop that only called `def leaf(x): return x`, `leaf` had
about 20% of the samples with `--blocking` and 1% to 3% without it. Compare with a
`--blocking` capture before you rely on the share of such a function. Check
`Target stopped % of runtime` to see what the stops cost, and lower `--rate` if it
is too much.

With `--native`, the threads already stop for each sample, so `--blocking`
rarely changes the result.

---

## See also

- [Sampling Python](sampling-python.md)
- [Native Stack Unwinding](native-unwinding.md)
- [Process Lifecycle](process-lifecycle.md#startup-polling): Runtime discovery through
  startup polling before sampling begins
- [Profiling Modes](../guide/concepts.md#profiling-modes-and-thread-state)
