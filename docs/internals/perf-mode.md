---
description: "How --perf records samples with Linux perf events, unwinds them, and adds Python and kernel frames."
---

# Sampling with `--perf`

With `--perf`, the Linux kernel takes the samples and Chronon turns them into a profile.
The default engine works the other way round: Chronon reads the target's memory on its
own schedule.

The kernel can see things that a reader of process memory cannot. It knows when a thread
is on a CPU, so the profile measures CPU time. It also knows its own stack, so one
profile can show Python, native, and kernel frames together. In exchange, perf mode
depends on kernel permissions and memory limits, and it needs
[perf support](#turning-it-on) in the Python interpreter to show Python names.

This page is for readers who want to know how that works. It follows one sample from the
[event](#performance-events) that triggers it, through the
[ring buffer](#the-ring-buffer), the [unwinder](#unwinding-in-chronons-process), and the
[lookup of Python names](#where-the-python-frames-come-from), to the
[output thread](#the-spool-file). [How perf mode works](#how-perf-mode-works) gives the
short version, and the sections after it can be read one at a time. If you came to fix a
recording, go straight to [Turning it on](#turning-it-on) for missing Python names,
[Kernel frames](#kernel-frames) for permission errors, or
[Reading the statistics](#reading-the-statistics) for lost or incomplete samples.

!!! note "Scope"
    Perf mode needs Linux 6.0 or newer, on x86-64 or AArch64. `chronon run --perf`
    replaces the ordinary sampler with a separate capture engine, so the
    options that shape Chronon's own sampler (`--mode`, `--blocking`,
    `--native`, and the rest) are rejected in perf mode. See
    [CLI Reference](../guide/cli-reference.md#stack-options) for the full list.

---

## How perf mode works

Chronon asks the kernel for *events* on the target through the `perf_event_open(2)`
system call. The event is a clock, `cpu-clock`, that advances only while a target thread
executes on a CPU. Each time the clock reaches the sampling interval, the kernel
interrupts the thread, copies its registers and part of its stack into a buffer that it
shares with Chronon, and lets the thread continue. Chronon drains the buffer and does
the rest of the work in its own process.

<figure class="chr-fig">
<svg viewBox="0 0 420 190" role="img" aria-labelledby="cpu-clock-title cpu-clock-desc">
  <title id="cpu-clock-title">The CPU clock stops while the thread sleeps</title>
  <desc id="cpu-clock-desc">A thread runs, sleeps, and runs again. The default engine takes samples at even distances all the time. Perf mode takes samples only while the thread runs.</desc>
  <text class="t-start" x="4" y="30">default</text>
  <text class="t-start" x="4" y="86.5">thread</text>
  <text class="t-start" x="4" y="143">--perf</text>
  <rect class="fig-box fig-box--accent" x="84" y="64" width="120" height="36"/>
  <text x="144" y="86.5">runs</text>
  <rect class="fig-box fig-box--muted" x="204" y="64" width="90" height="36"/>
  <text class="t-off" x="249" y="86.5">sleeps</text>
  <rect class="fig-box fig-box--accent" x="294" y="64" width="120" height="36"/>
  <text x="354" y="86.5">runs</text>
  <circle class="fig-dot" cx="99" cy="25.5" r="5"/>
  <circle class="fig-dot" cx="129" cy="25.5" r="5"/>
  <circle class="fig-dot" cx="159" cy="25.5" r="5"/>
  <circle class="fig-dot" cx="189" cy="25.5" r="5"/>
  <circle class="fig-dot" cx="219" cy="25.5" r="5"/>
  <circle class="fig-dot" cx="249" cy="25.5" r="5"/>
  <circle class="fig-dot" cx="279" cy="25.5" r="5"/>
  <circle class="fig-dot" cx="309" cy="25.5" r="5"/>
  <circle class="fig-dot" cx="339" cy="25.5" r="5"/>
  <circle class="fig-dot" cx="369" cy="25.5" r="5"/>
  <circle class="fig-dot" cx="399" cy="25.5" r="5"/>
  <circle class="fig-dot" cx="99" cy="138.5" r="5"/>
  <circle class="fig-dot" cx="129" cy="138.5" r="5"/>
  <circle class="fig-dot" cx="159" cy="138.5" r="5"/>
  <circle class="fig-dot" cx="189" cy="138.5" r="5"/>
  <circle class="fig-dot" cx="309" cy="138.5" r="5"/>
  <circle class="fig-dot" cx="339" cy="138.5" r="5"/>
  <circle class="fig-dot" cx="369" cy="138.5" r="5"/>
  <circle class="fig-dot" cx="399" cy="138.5" r="5"/>
  <path class="fig-line" d="M84 176 H413" marker-end="url(#arrow)"/>
  <text class="t-sm t-start" x="4" y="180">time</text>
</svg>
<figcaption>Each dot is a sample. The CPU clock of <code>--perf</code> stops while the thread sleeps.</figcaption>
</figure>

The result is one stack that crosses every layer. This sample comes from a small script,
`worker.py`, recorded with
`chronon run --perf -f stackcollapse -o worker.txt -- python3.14 worker.py`. It is
printed here with one frame per line, outermost first, and with some frames left out:

```text
_libc_start_call_main [libc.so.6:59]
<module> (worker.py)
main (worker.py)
process_data (worker.py)
int_free_chunk [libc.so.6:4368]
systrim [libc.so.6:2775]
...
_brk [libc.so.6:37]
[kernel]+0xffffffff8b40012a [[kernel]]
[kernel]+0xffffffff8cb17b64 [[kernel]]
...
```

Read from the top, the Python function `process_data` released memory, the C library
decided to shrink the heap, and the `brk` system call took the thread into the kernel.
The kernel frames have only addresses because the machine hides its kernel symbols from
ordinary users, which [Kernel frames](#kernel-frames) explains.

**Threads produce samples only during CPU execution.** The CPU clock stands still while
a thread sleeps or waits for I/O, so a program that is mostly blocked can produce an
almost empty profile. The `--mode cpu` option also selects CPU activity, but it does so
with Chronon's own sampler and the thread states that the operating system reports.

| | Default engine | `--perf` |
|---|---|---|
| Who schedules a sample | Chronon's timer | A CPU-clock event |
| Time base | Wall clock | CPU time |
| Target is stopped | Only with `--blocking`, `--native`, or `--native-only` | Briefly when attaching. Never for a command that Chronon launches, unless a child process needs its own events |
| Stack capture | Read from target memory | Copied by the kernel into a record |

[Differences from the default engine](#differences-from-the-default-engine) compares the
features of the two.

---

## Performance events

Everything starts with the choice of event. Linux perf offers hardware events, such as
CPU cycles, which use the CPU's Performance Monitoring Unit (PMU), and software events,
such as CPU time, which use kernel timers and need no PMU. Both go through
`perf_event_open(2)`.

Chronon always uses the software CPU clock (`PERF_TYPE_SOFTWARE` with
`PERF_COUNT_SW_CPU_CLOCK`) and does not try hardware cycles first. A hardware-cycle
sample taken while the kernel executes can contain user registers and stack bytes that
do not belong together, and the unwinder then reports the wrong callers in generated
code. CPU-clock events avoid that problem.

### Counting versus sampling

An event can simply be counted, or it can trigger a sample that records the thread's state.
The kernel offers two ways to say how often a sample is due:

- **By period.** Request one sample after a fixed event count.
  For a CPU-clock event, the period measures CPU time in nanoseconds.
- **By frequency.** Request a target number of samples per second of CPU time.
  For hardware events, the kernel adjusts the period to approach that frequency.
  For CPU-clock events, it converts the frequency to a fixed period.

Chronon uses frequency mode. With `--rate 100`, a thread that never leaves the CPU
produces approximately 100 samples per second, a thread that executes half the time
produces approximately 50, and two busy threads produce approximately 200 together.

!!! info "Kernel sample rate limits"
    `/proc/sys/kernel/perf_event_max_sample_rate` limits the frequency that an event can request,
    and the kernel can lower this limit if capture uses too much CPU time.
    Chronon reads the limit before it opens events. If `--rate` is higher, Chronon reduces it and
    prints a warning with the selected rate. `--rate 0` and `--rate max` select the current limit.

Software events still require Linux perf permissions. Container policies,
seccomp filters, and kernel resource limits can prevent capture even when
the machine supports CPU-clock events.

---

## Opening the events

Chronon needs one event for each thread on each CPU. The reason lies in how
`perf_event_open(2)` names its target, which is always a pair of task and CPU:

```
perf_event_open(&attr, pid, cpu, group_fd, flags)
                       ^^^  ^^^
```

- `pid` selects which task to follow. A specific thread ID means "count only
  while this thread runs". `-1` means every task on the machine, which needs
  privileges.
- `cpu` selects which core to count on. `-1` means "follow the task wherever
  the scheduler puts it", and a specific core means "count only what happens
  here".

`attr` describes the event itself, and
[Event attributes Chronon uses](#event-attributes-chronon-uses) lists its fields. The
call returns a file descriptor. `ioctl` controls the event through it, and `mmap(2)`
maps the event's sample buffer into the profiler.

One event per thread with `cpu = -1` would be the simplest choice, but the kernel
refuses to map a buffer for such an event if new threads are to inherit it. Chronon
therefore opens the full grid. On a 16-core machine, three target threads need 48 file
descriptors before the first sample. If the process runs out of descriptors, Chronon
raises its soft limit to the hard limit and tries again.

<figure class="chr-fig">
<svg viewBox="0 0 436 210" role="img" aria-labelledby="events-and-rings-title events-and-rings-desc">
  <title id="events-and-rings-title">One event for each thread on each CPU, and one ring buffer for each CPU</title>
  <desc id="events-and-rings-desc">A grid of events with three threads as rows and four CPUs as columns. The three events of a CPU all write to the ring buffer of that CPU.</desc>
  <text class="t-sm" x="120" y="16">CPU 0</text>
  <text class="t-sm" x="204" y="16">CPU 1</text>
  <text class="t-sm" x="288" y="16">CPU 2</text>
  <text class="t-sm" x="372" y="16">CPU 3</text>
  <text class="t-start" x="4" y="45.5">main thread</text>
  <rect class="fig-panel" x="92" y="26" width="56" height="30" rx="5"/>
  <text class="t-sm" x="120" y="45">event</text>
  <rect class="fig-panel" x="176" y="26" width="56" height="30" rx="5"/>
  <text class="t-sm" x="204" y="45">event</text>
  <rect class="fig-panel" x="260" y="26" width="56" height="30" rx="5"/>
  <text class="t-sm" x="288" y="45">event</text>
  <rect class="fig-panel" x="344" y="26" width="56" height="30" rx="5"/>
  <text class="t-sm" x="372" y="45">event</text>
  <text class="t-start" x="4" y="85.5">worker 1</text>
  <rect class="fig-panel" x="92" y="66" width="56" height="30" rx="5"/>
  <text class="t-sm" x="120" y="85">event</text>
  <rect class="fig-panel" x="176" y="66" width="56" height="30" rx="5"/>
  <text class="t-sm" x="204" y="85">event</text>
  <rect class="fig-panel" x="260" y="66" width="56" height="30" rx="5"/>
  <text class="t-sm" x="288" y="85">event</text>
  <rect class="fig-panel" x="344" y="66" width="56" height="30" rx="5"/>
  <text class="t-sm" x="372" y="85">event</text>
  <text class="t-start" x="4" y="125.5">worker 2</text>
  <rect class="fig-panel" x="92" y="106" width="56" height="30" rx="5"/>
  <text class="t-sm" x="120" y="125">event</text>
  <rect class="fig-panel" x="176" y="106" width="56" height="30" rx="5"/>
  <text class="t-sm" x="204" y="125">event</text>
  <rect class="fig-panel" x="260" y="106" width="56" height="30" rx="5"/>
  <text class="t-sm" x="288" y="125">event</text>
  <rect class="fig-panel" x="344" y="106" width="56" height="30" rx="5"/>
  <text class="t-sm" x="372" y="125">event</text>
  <path class="fig-line" d="M148 41 H158 M148 81 H158 M148 121 H158"/>
  <path class="fig-line" d="M158 41 V160.5" marker-end="url(#arrow)"/>
  <circle class="fig-box fig-box--accent" cx="158" cy="184" r="22"/>
  <circle class="fig-hole" cx="158" cy="184" r="12"/>
  <path class="fig-line" d="M232 41 H242 M232 81 H242 M232 121 H242"/>
  <path class="fig-line" d="M242 41 V160.5" marker-end="url(#arrow)"/>
  <circle class="fig-box fig-box--accent" cx="242" cy="184" r="22"/>
  <circle class="fig-hole" cx="242" cy="184" r="12"/>
  <path class="fig-line" d="M316 41 H326 M316 81 H326 M316 121 H326"/>
  <path class="fig-line" d="M326 41 V160.5" marker-end="url(#arrow)"/>
  <circle class="fig-box fig-box--accent" cx="326" cy="184" r="22"/>
  <circle class="fig-hole" cx="326" cy="184" r="12"/>
  <path class="fig-line" d="M400 41 H410 M400 81 H410 M400 121 H410"/>
  <path class="fig-line" d="M410 41 V160.5" marker-end="url(#arrow)"/>
  <circle class="fig-box fig-box--accent" cx="410" cy="184" r="22"/>
  <circle class="fig-hole" cx="410" cy="184" r="12"/>
  <text class="t-accent t-start" x="4" y="188.5">ring buffers</text>
</svg>
<figcaption>Three threads on four CPUs need 12 events, but only four ring buffers.</figcaption>
</figure>

On the 16-core machine, the 48 events share 16 buffers, one *ring* per core, regardless
of the target's thread count. The first event opened on a CPU allocates its ring, and
Chronon points every other event on that CPU at it with `PERF_EVENT_IOC_SET_OUTPUT`.
Threads that start later are covered by the `inherit` flag: when a task with an event
creates another task, the new task receives a copy of the event that writes to the same
buffer. Chronon sets the flag in one of two ways:

- Without `--subprocesses`, inheritance covers **new threads** of the profiled
  process.
- With `--subprocesses`, it covers **new child processes** as well, which is
  how a whole process tree lands in one recording instead of one output file
  per child.

Some kernels reject thread-only inheritance. If the call fails with `EINVAL`, `ENOSYS`,
or `EOPNOTSUPP`, Chronon retries without inheritance and discovers new threads through
[lifecycle records](#tracking-a-changing-process) and from `/proc/<pid>/task`, which it
reads every 100 ms.

### First things first

An address means nothing until Chronon knows which file occupies that part of the
target's memory. It needs this table of mappings from the very first sample, so that it
can later turn an instruction pointer into an offset inside a file such as
`libssl.so.3`. A launched command and an existing process get there in different ways.

**`chronon run --perf -- <command>`.** Chronon forks a child that waits on a pipe before
`execve`, opens events for the child's PID with `enable_on_exec`, and then releases the
pipe. The events start when the child executes the target program, and the kernel
reports each executable mapping as the program loads it. The target never needs to be
suspended.

**`chronon run --perf --pid <pid>`.** An existing process already has its mappings, and
they can change while Chronon reads them. Chronon therefore suspends it during setup:

1. Send `SIGSTOP` (through a pidfd, a file descriptor that keeps pointing at the
   same process, when one is available, otherwise `kill(2)`), and skip this entirely if the
   process is already fully stopped.
2. Poll `/proc/<pid>/task` every 5 ms until every thread is in state `T` and the
   thread list is identical across two consecutive reads. If the
   process does not settle within two seconds, Chronon resumes it and the attach fails.
3. Open the events for every thread on every CPU. They are created disabled, so
   nothing is counted yet.
4. Read `/proc/<pid>/maps` and record the initial module set.
5. Enable every counter, then send `SIGCONT`.

The pause grows with the number of threads and cores, because step 3 opens one
descriptor per pair. Without `--subprocesses`, it is the only suspension of a perf
capture. With `--subprocesses`, Chronon attaches to each existing descendant in the same
way, and it can stop a child later if that child did not inherit its events.

---

## The ring buffer

The timer handler that takes a sample runs on the CPU of the interrupted thread, where
it cannot write files, allocate memory, or block. All it can do is append to memory that
already exists. That memory is the ring buffer, which Chronon maps with `mmap(2)` on a
perf event descriptor and which contains **one metadata page and a power-of-two number
of data pages**.

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 420 292" role="img" aria-labelledby="ring-buffer-title ring-buffer-desc">
  <title id="ring-buffer-title">The kernel writes to the ring and Chronon reads behind it</title>
  <desc id="ring-buffer-desc">A ring seen from above. The kernel writes clockwise at the head. Chronon follows clockwise at the tail. The shaded part between them holds the records that Chronon has not read yet.</desc>
  <g transform="translate(210 146)">
    <circle class="pf-unread" r="82" pathLength="360"/>
    <circle class="fig-box" r="96"/>
    <circle class="fig-box" r="68"/>
    <g class="pf-head">
      <path class="fig-line fig-line--accent fig-line--strong" d="M55.4 -32 L86.6 -50"/>
      <g transform="translate(110.9 -64)"><g class="pf-head-up"><text class="t-accent" y="-3">kernel</text><text class="t-accent" y="13">writes</text></g></g>
    </g>
    <g class="pf-tail">
      <path class="fig-line fig-line--strong" d="M-32 -55.4 L-50 -86.6"/>
      <g transform="translate(-14 -24.2)"><g class="pf-tail-up"><text y="-3">Chronon</text><text y="13">reads</text></g></g>
    </g>
  </g>
</svg>
<figcaption>The kernel writes, and Chronon follows. The shaded part is still unread.</figcaption>
</figure>

### The two cursors

Two counters in the metadata page (`struct perf_event_mmap_page`) carry the entire
protocol between the kernel and Chronon. `data_head` counts the bytes produced, and
`data_tail` counts the bytes consumed. Both are absolute positions that only increase,
so `head - tail` is always the number of unread bytes. When that number reaches the size
of the data area, the ring is full and the kernel drops new events. Because the size is
a power of two, `position & (size - 1)` turns a position into an offset within the data
area.

### Sizing the ring

A larger ring survives longer delays in the reader, but the kernel pins its memory, so
the size is a trade-off that Chronon has to choose. Each ring holds **32 samples' worth
of stack snapshot**:

```
capacity = max(stack_size, page_size) × 32,   rounded up to a power of two,
                                              floored at 64 KiB
```

By default, Chronon requests the largest stack copy that perf supports, close to 64 KiB,
which makes each ring 2 MiB.

That is approximately four times what the kernel allows by default. An unprivileged user
can pin `/proc/sys/kernel/perf_event_mlock_kb` (516 KiB with 4 KiB pages) for each
online CPU, plus the process's `RLIMIT_MEMLOCK`. `CAP_IPC_LOCK` or
`perf_event_paranoid = -1` removes this limit.

If `mmap` fails, Chronon halves the page count and retries, down to the smallest ring
that can hold one complete record. If a later CPU still does not fit, Chronon reopens
the rings of all CPUs at half the size. Smaller rings fill sooner and lose more events,
which the [capture statistics](#reading-the-statistics) report. A smaller
`--native-stack-size` reduces ring memory in proportion and can resolve a memory-lock
failure. At the other end, a ring cannot exceed 256 MiB, and all rings of a capture
together cannot exceed 1 GiB.

### Waking up

Chronon sleeps until a ring has enough data to be worth a visit. It registers each
ring's file descriptor with an event loop, and a ring becomes readable when one eighth
of it, the *watermark*, holds unread data. By default that is four samples of the 32
that fit. At `--rate 4999`, one busy thread fills the whole ring in 6.4 ms. A 100 ms
timeout on that wait also lets Chronon check whether the target has exited or the
requested duration has passed.

### When the ring fills up

If Chronon does not drain fast enough, the kernel does the only thing it can: it drops
new records and counts them. The count comes back in two forms, a `PERF_RECORD_LOST`
record in the stream and a lost counter readable from each event. Chronon uses the
counters and ignores the record, which would count the same loss twice.

Dropped events do not corrupt a profile. They thin it out, unevenly, because the busiest
CPUs fill their rings first. When loss reaches one percent of all sampling events,
Chronon warns and tells you what to do about it: lower `--rate`, profile fewer
processes, or leave the machine some spare capacity.

The ring also carries records about mappings, threads, and `execve` calls, so a loss can
hide a change in the target. After each loss, Chronon schedules a reconciliation pass,
which runs at most every 250 ms and compares each tracked process with `/proc` to repair
the missing state where possible.

### Memory barriers

This part and the next one matter only if you work on the code that reads the ring.

The kernel writes a record's bytes before it updates `data_head`, but on a CPU with weak
memory ordering a reader can see the new head before the bytes. Two barriers enforce the
order:

1. Read `data_head` and issue an **acquire** fence before record access.
   This pairs with the kernel's release and makes the associated bytes visible.
2. Issue an **acquire-release** fence before the `data_tail` update.
   The update permits the kernel to overwrite that space, so all reads from it must be complete.

To avoid copying every sample, Chronon parses records in place, inside the live mapping.
The cost is that the kernel cannot reuse that space until Chronon has finished with the
record, so the tail advances when a record is released, which can be long after it is
parsed. Records can also be released out of order. The tail then moves only past the
oldest records that are all finished, and one record still in use holds back everything
after it. For that reason, a sample that is still queued after a drain is copied out.

### Wrapping the ring

The kernel appends records without padding, so a record can start at the end of the data
area and continue at its beginning. Such a record is not contiguous in memory. Chronon
copies it to an aligned scratch buffer and parses the copy.

---

## What one sample record contains

A `PERF_RECORD_SAMPLE` is a flat sequence of fields in a fixed order. The `sample_type`
bitmask in the [event attributes](#event-attributes-chronon-uses) decides which fields
are present.

| Field | Meaning |
|---|---|
| `type`, `misc`, `size` | The header that starts every record |
| `ip` | Where the thread was at the CPU-clock event |
| `pid`, `tid` | The thread that was interrupted. A sample without a `tid` is discarded |
| `time` | `CLOCK_MONOTONIC`, the same clock on every CPU, so that the streams of all CPUs can be merged |
| `nr`, `ips[nr]` | The kernel's walk of its own stack. The user half is excluded when the event is opened |
| `abi`, `regs[n]` | On x86-64, 16 general registers and the instruction pointer. On AArch64, `pc`, `lr`, `sp`, and `x29` |
| `size`, `data[size]`, `dyn_size` | The copy of the top of the user stack. `dyn_size` says how much the kernel really copied, which is less if the stack is smaller |

The last two rows, the user registers and the raw stack bytes, are the reason perf mode
produces usable native stacks.

### Why the kernel copies raw stack bytes

The kernel copies the stack because it cannot unwind it. Most user-space code can only
be unwound with DWARF rules: tables in the
[`.eh_frame`](native-unwinding.md#strategy-2-dwarf-unwinding) section of each library
that say, for every instruction, where the caller's return address is. An interrupt
handler cannot take the page faults, sleeps, or allocations that reading those tables
requires.

So the handler takes a snapshot instead. `PERF_SAMPLE_REGS_USER` supplies the registers,
and `PERF_SAMPLE_STACK_USER` copies stack bytes from the stack pointer toward higher
addresses. Both come from the same interrupt, so they are consistent with each other,
and Chronon can unwind them later in its own process.

The `--native` mode takes
[the same kind of snapshot](native-unwinding.md#why-we-must-stop-the-target), but
Chronon has to stop the thread with ptrace to get it.

The snapshot has a hard size limit. A perf record stores its size in 16 bits and cannot
exceed 65,535 bytes, the stack must share that space with the other fields, and the
requested size must be a multiple of eight. Chronon requests **65,528 bytes** by
default. It rounds a smaller `--native-stack-size` up to the next multiple of eight and
rejects a larger one. The other fields can reduce the space further, so the kernel
reports the size it actually copied in `dyn_size`.

A typical frame occupies tens to hundreds of bytes, so the copy holds most stacks
completely. Deep recursion can exceed it, and so can a single generated frame larger
than the copy, which then loses its caller.
[Unwinding in Chronon's process](#unwinding-in-chronons-process) describes the marker
that identifies those stacks.

---

## Draining the rings in time order

Each ring is in time order, but the rings are independent, and a thread that moves
between CPUs leaves records in several of them. A profile assembled in the wrong order
is wrong in ways that are hard to see: a thread appears to exit before its last sample,
or an `mmap` lands after the samples that needed it.

The obvious fix, "buffer everything and sort at the end", does not work for a recording
that streams to a live consumer. Chronon merges the rings incrementally instead.

Chronon visits the rings in a fixed round-robin order and puts their records into a
min-heap ordered by timestamp. A record stays in the heap until every ring has been
visited again after its insertion, because until then another ring could still supply an
earlier one. The top of the heap is then safe to release. Records with equal timestamps
keep their insertion order.

<figure class="chr-fig chr-moves" style="--t:14s">
<svg viewBox="0 0 420 228" role="img" aria-labelledby="merge-rings-title merge-rings-desc">
  <title id="merge-rings-title">A record waits until the rings have been read again</title>
  <desc id="merge-rings-desc">Chronon reads the ring of CPU 0 and gets the record of 12 ms, which waits. It reads the ring of CPU 1 and gets an older record, of 9 ms, which waits too. It reads both rings again and finds nothing older. Then the record of 9 ms goes into the merged stream, and after it the one of 12 ms.</desc>
  <text class="t-start" x="4" y="30.5">CPU 0</text>
  <rect class="fig-panel" x="72" y="8" width="344" height="36" rx="6"/>
  <text class="t-start" x="4" y="78.5">CPU 1</text>
  <rect class="fig-panel" x="72" y="56" width="344" height="36" rx="6"/>
  <text class="t-start" x="4" y="142.5">waiting</text>
  <rect class="fig-panel" x="72" y="120" width="344" height="36" rx="6"/>
  <text class="t-accent t-start" x="4" y="206.5">merged</text>
  <rect class="fig-box fig-box--accent" x="72" y="184" width="344" height="36" rx="6"/>
  <rect class="fig-box fig-box--muted" x="176" y="14" width="60" height="24" rx="5"/>
  <rect class="fig-box fig-box--muted" x="92" y="62" width="60" height="24" rx="5"/>
  <g class="fig-blink" style="--at:0.4"><rect class="fig-ring" x="72" y="8" width="344" height="36" rx="6"/><text class="t-accent t-end" x="404" y="30.5">Chronon reads</text></g>
  <g class="fig-blink" style="--at:3.2"><rect class="fig-ring" x="72" y="56" width="344" height="36" rx="6"/><text class="t-accent t-end" x="404" y="78.5">Chronon reads</text></g>
  <g class="fig-blink" style="--at:5.6"><rect class="fig-ring" x="72" y="8" width="344" height="36" rx="6"/><text class="t-accent t-end" x="404" y="30.5">nothing older</text></g>
  <g class="fig-blink" style="--at:7.2"><rect class="fig-ring" x="72" y="56" width="344" height="36" rx="6"/><text class="t-accent t-end" x="404" y="78.5">nothing older</text></g>
  <text class="t-off fig-only-1 t-end" x="404" y="78.5">not read yet</text>
  <g class="fig-move-4" style="--y:64px;animation-timing-function:cubic-bezier(.9,0,1,.1)"><g class="fig-move-1" style="--y:112px;animation-timing-function:cubic-bezier(.9,0,1,.1)"><rect class="fig-mask" x="176" y="14" width="60" height="24" rx="5"/><rect class="fig-box fig-box--accent" x="176" y="14" width="60" height="24" rx="5"/><text class="t-mono" x="206" y="30.5">12 ms</text></g></g>
  <g class="fig-move-4" style="--y:64px;animation-timing-function:cubic-bezier(.1,1,.2,1)"><g class="fig-move-2" style="--y:64px;animation-timing-function:cubic-bezier(.9,0,1,.1)"><rect class="fig-mask" x="92" y="62" width="60" height="24" rx="5"/><rect class="fig-box fig-box--accent" x="92" y="62" width="60" height="24" rx="5"/><text class="t-mono" x="122" y="78.5">9 ms</text></g></g>
</svg>
<figcaption>A record waits, because another ring can still hold an older one. Chronon reads the rings again before it lets the record go.</figcaption>
</figure>

Two cases end the wait early. Every 500 ms, before it hands data to the output thread,
Chronon releases the records that are still held, in timestamp order. A record that does
not decode stops the recording with an error.

---

## Unwinding in Chronon's process

Each released sample arrives as a set of registers and a block of stack bytes, and the
unwinder turns them into a list of return addresses.
[Native Stack Unwinding](native-unwinding.md#unwinding-reconstructing-the-call-chain)
explains how that walk works. Perf mode uses the same framehop DWARF unwinder as
`--native`, with a different source of memory.

<figure class="chr-fig">
<svg viewBox="0 0 420 208" role="img" aria-labelledby="stack-copy-title stack-copy-desc">
  <title id="stack-copy-title">The end of the stack copy is the end of the call chain</title>
  <desc id="stack-copy-desc">The registers give the newest frame, read. The copy of the stack gives its callers, _Py_read and _io_FileIO_read_impl. The part of the stack that was not copied gives only a stack truncated marker.</desc>
  <rect class="fig-box fig-box--accent" x="4" y="6" width="160" height="40" rx="6"/>
  <text x="84" y="30.5">registers</text>
  <rect class="fig-box fig-box--accent" x="4" y="58" width="160" height="92" rx="6"/>
  <text x="84" y="108.5">copy of the stack</text>
  <rect class="fig-box fig-box--muted" x="4" y="162" width="160" height="40" rx="6"/>
  <text x="84" y="186.5">not copied</text>
  <path class="fig-line" d="M164 26 H234.5" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="236" y="6" width="180" height="40" rx="6"/>
  <text class="t-mono" x="326" y="30.5">read</text>
  <path class="fig-line" d="M164 78 H234.5" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="236" y="58" width="180" height="40" rx="6"/>
  <text class="t-mono" x="326" y="82.5">_Py_read</text>
  <path class="fig-line" d="M164 130 H234.5" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="236" y="110" width="180" height="40" rx="6"/>
  <text class="t-mono" x="326" y="134.5">_io_FileIO_read_impl</text>
  <path class="fig-line fig-line--dash" d="M164 182 H234.5" marker-end="url(#arrow)"/>
  <rect class="fig-box fig-box--warn" x="236" y="162" width="180" height="40" rx="6"/>
  <text class="t-mono t-warn" x="326" y="186.5">&lt;stack truncated&gt;</text>
</svg>
<figcaption>The unwinder finds callers in the copy of the stack. Where the copy ends, the chain ends.</figcaption>
</figure>

When the unwinder asks for a stack address, Chronon answers from the record, with an
index relative to the sampled stack pointer:

```
index = (address - sample_rsp) / 8
```

An address outside the copy cannot be read, and the unwind ends there. Any unwind that
ends in an error, or that reaches 1,024 user frames, gets a `<stack truncated>` marker
as its outermost frame, so an incomplete stack is always recognizable in the output.
`--show-stats` counts these failures. It also counts, by reason, the steps where DWARF
rules were not usable and the unwinder fell back to frame pointers.

### Kernel frames and user frames

Kernel frames and user frames come from different places in the same record.

For **kernel** frames, Chronon uses the kernel part of `PERF_SAMPLE_CALLCHAIN` directly.
The kernel can walk its own stack inside the interrupt handler, because the code and
tables that it needs for that are always in memory.

For **user** frames, the kernel's callchain is close to useless, because the handler can
only follow frame pointers, which many release builds omit. Chronon sets
`exclude_callchain_user` to leave that part out and unwinds the registers and the stack
copy instead. Any user callchain frames that arrive anyway are dropped and counted as
`Ignored user callchain frames`.

Chronon then joins the two halves, with the kernel frames innermost, closest to the
interrupt, and the DWARF-unwound user frames beneath them.

<figure class="chr-fig">
<svg viewBox="0 0 420 240" role="img" aria-labelledby="record-to-stack-title record-to-stack-desc">
  <title id="record-to-stack-title">One record becomes one stack</title>
  <desc id="record-to-stack-desc">The kernel callchain in the record gives the kernel frames at the top of the stack. Chronon unwinds the registers and the stack copy to get the user frames below them: _brk, int_free_chunk, process_data, and main.</desc>
  <text class="t-title" x="77" y="16">RECORD</text>
  <text class="t-title" x="343" y="16">STACK</text>
  <rect class="fig-box" x="4" y="41" width="146" height="34" rx="5"/>
  <text x="77" y="62.5">kernel callchain</text>
  <rect class="fig-box fig-box--accent" x="4" y="125" width="146" height="34" rx="5"/>
  <text x="77" y="146.5">registers</text>
  <rect class="fig-box fig-box--accent" x="4" y="169" width="146" height="34" rx="5"/>
  <text x="77" y="190.5">stack copy</text>
  <rect class="fig-panel" x="270" y="30" width="146" height="28"/>
  <text class="t-mono" x="343" y="48.5">[kernel]</text>
  <rect class="fig-panel" x="270" y="58" width="146" height="28"/>
  <text class="t-mono" x="343" y="76.5">[kernel]</text>
  <rect class="fig-box fig-box--accent" x="270" y="94" width="146" height="28"/>
  <text class="t-mono" x="343" y="112.5">_brk</text>
  <rect class="fig-box fig-box--accent" x="270" y="122" width="146" height="28"/>
  <text class="t-mono" x="343" y="140.5">…</text>
  <rect class="fig-box fig-box--accent" x="270" y="150" width="146" height="28"/>
  <text class="t-mono" x="343" y="168.5">int_free_chunk</text>
  <rect class="fig-box fig-box--accent" x="270" y="178" width="146" height="28"/>
  <text class="t-mono" x="343" y="196.5">process_data</text>
  <rect class="fig-box fig-box--accent" x="270" y="206" width="146" height="28"/>
  <text class="t-mono" x="343" y="224.5">main</text>
  <path class="fig-line" d="M150 58 H268.5" marker-end="url(#arrow)"/>
  <path class="fig-line fig-line--accent" d="M150 142 H176 V186 H150"/>
  <path class="fig-line fig-line--accent" d="M176 164 H268.5" marker-end="url(#arrow-accent)"/>
  <text class="t-accent" x="220" y="155">unwind</text>
  <text x="209" y="49">copied</text>
</svg>
<figcaption>The kernel has already walked its own frames. Chronon unwinds the user frames.</figcaption>
</figure>

---

## Where the Python frames come from

A native stack shows that the interpreter is running, but the interpreter's own frames
do not say which Python function it executes. The default engine finds out from
CPython's frame objects. Perf mode has only machine addresses, so it relies on CPython's
perf support, available since Python 3.12, which gives each Python function a machine
address of its own.

### The trampoline

With perf support, CPython allocates a small piece of machine code, a **trampoline**,
for each code object it executes, and calls its eval loop through it. The trampolines
live in an anonymous executable mapping. Each one has its own address range, so the call
leaves a return address on the machine stack that identifies one Python function:

<figure class="chr-fig">
<svg viewBox="0 0 420 254" role="img" aria-labelledby="perf-support-title perf-support-desc">
  <title id="perf-support-title">The same Python calls on the machine stack, without and with perf support</title>
  <desc id="perf-support-desc">Without perf support, one eval loop frame runs all three Python functions. With perf support, the functions process_data, main and module each have an eval loop frame and, below it, a trampoline frame of their own.</desc>
  <text class="t-title" x="100" y="18">WITHOUT</text>
  <text class="t-title" x="320" y="18">WITH PERF SUPPORT</text>
  <rect class="fig-panel" x="8" y="32" width="184" height="216"/>
  <text class="t-mono" x="100" y="144.5">eval loop</text>
  <rect class="fig-panel" x="228" y="32" width="184" height="36"/>
  <text class="t-mono" x="320" y="54.5">eval loop</text>
  <rect class="fig-panel" x="228" y="104" width="184" height="36"/>
  <text class="t-mono" x="320" y="126.5">eval loop</text>
  <rect class="fig-panel" x="228" y="176" width="184" height="36"/>
  <text class="t-mono" x="320" y="198.5">eval loop</text>
  <rect class="fig-box fig-box--accent" x="228" y="68" width="184" height="36"/>
  <text class="t-mono" x="320" y="90.5">py::process_data</text>
  <rect class="fig-box fig-box--accent" x="228" y="140" width="184" height="36"/>
  <text class="t-mono" x="320" y="162.5">py::main</text>
  <rect class="fig-box fig-box--accent" x="228" y="212" width="184" height="36"/>
  <text class="t-mono" x="320" y="234.5">py::&lt;module&gt;</text>
</svg>
<figcaption>The same three Python calls on the machine stack. With perf support, each function has a named frame.</figcaption>
</figure>

CPython writes each range to `/tmp/perf-<pid>.map`:

```
7f2a1c3b0000 8 py::<module>:/app/worker.py
7f2a1c3b0020 8 py::main:/app/worker.py
7f2a1c3b0040 8 py::process_data:/app/worker.py
```

The format predates Python's perf support by years. It is the convention JITs use to tell
`perf` about code they generated at runtime: start address in hex, length in
hex, and a name. The `py::` prefix and the `function:file` shape are CPython's
addition. The address `0x7f2a1c3b0044` falls inside the third range, so it means
`process_data`.

### Reading it back

When an address falls in an anonymous mapping (`//anon`, `[anon:…]`, or `[heap]`, for
example), Chronon looks it up in that process's perf map. It sorts the entries by start
address and finds the range with a binary search. An entry with the `py::` prefix
becomes a Python frame with a function name and file, and any other entry becomes a
native frame.

The interpreter appends entries as it executes new code objects, so Chronon rereads the
file when its size or timestamp changes and uses the new entries for later samples. It
ignores a perf map larger than 64 MiB.

Code from other JIT compilers can take a separate path: Chronon reads
[GDB JIT registrations](native-unwinding.md#linux-jit-code) from target memory for
symbols and unwind data.

### Turning it on

Python perf support is off by default because trampolines cost a little on every
call. It is enabled with `-X perf` or `PYTHONPERFSUPPORT=1`, and the two entry
points differ:

- **Spawning** (`chronon run --perf -- python app.py`) sets
  `PYTHONPERFSUPPORT=1` in the child's environment. Nothing else is needed.
- **Attaching** (`chronon run --perf --pid 1234`) cannot change the environment
  of an active process. If the target was not started with perf
  support, the perf map does not exist, and Chronon cannot recover Python frames.

When you attach to a process that looks like Python and `/tmp/perf-<pid>.map` is
missing, Chronon warns and records anyway. The profile then has native and kernel frames
but no Python functions. These stacks can be very short, because Chronon hides the
interpreter's internal frames by default. `--show-python-runtime` shows them.

!!! warning "Trampolines are installed lazily"
    A code object receives a trampoline on its first execution with perf support.
    Functions that execute before that point can retain direct eval-loop calls and lack
    named trampoline frames.
    Enable perf support before the target program starts.

A few samples land inside a trampoline before its frame is set up, and they would charge
the cost to the stub instead of the target function. Chronon recognizes them as stacks
of at most three frames that include the interpreter's trampoline entry symbol, and
drops them. The `Chronon filtered bad stacks` counter in `--show-stats` reports how
many.

### Cleaning up

The interpreter leaves its perf maps in `/tmp`, so Chronon removes them for targets that
it started. It records each map's device, inode, size, and timestamps, and after the
target exits it deletes only files that still match. If another process has reused the
PID and replaced the file, the new file stays.

---

## Tracking a changing process

A process keeps changing while it is recorded: it loads libraries, starts threads, and
can replace itself with `execve`. The kernel reports each change as a *lifecycle record*
in the same rings as the samples, so after the merge Chronon sees every change in order
with the samples around it.

| Record | What it means | What Chronon does |
|---|---|---|
| `PERF_RECORD_MMAP2` | An executable region was mapped into a process | Add it to that process's module table so later addresses resolve |
| `PERF_RECORD_COMM` | A task was renamed, usually by `execve` | If it confirms an exec, retire every module |
| `PERF_RECORD_FORK` | A thread or process was created | Track the new thread. With `--subprocesses`, clone the parent's module table for a new child |
| `PERF_RECORD_EXIT` | A task exited | Retire the thread. Retire the process only once `/proc` or a pidfd confirms the group is gone |

Two of these need more care.

**Exec replaces the address space.** The process keeps its PID after `execve`, but its
old mappings are gone. Chronon retires those modules and rebuilds the table from the
`MMAP2` records that follow. It does not read `/proc/<pid>/maps` at this point, because
that file shows the state now, while the record stream may still be before the exec. A
`COMM` record without an exec flag counts as exec only if the executable's device and
inode changed.

**Leader exit does not imply process exit.** The main thread can call `pthread_exit`
while its siblings continue. Its `EXIT` record has `pid == tid` and looks like the end
of the process, so Chronon retires only that thread and waits for a pidfd or `/proc` to
confirm that the process is gone.

[Lost records](#when-the-ring-fills-up) can leave a mapping absent from the table until
the next reconciliation pass. If an instruction pointer falls outside all known
mappings, Chronon rereads `/proc/<pid>/maps` for that page and registers any new mapping
it finds. It does so once per page until the mappings change, because some addresses,
such as JIT regions or deleted files, never resolve.

---

## The spool file

Resolving symbols can mean parsing the debug info of large binaries or waiting for a
debuginfod download. If the thread that reads the rings did this work, the rings would
fill and the kernel would drop samples. Perf mode therefore uses two threads with a file
between them.

The **recorder thread** does everything up to this point: it drains the rings, orders
the records, unwinds the samples, and appends the result to a compact binary spool. It
stores each distinct frame, stack, thread, and module once, so a repeated stack needs
only integer references. It reads the unwind tables of mapped files but does not resolve
symbols, and it publishes what it has written every 500 ms.

The **output thread** memory-maps the spool, decodes the published records, resolves
symbols, and passes the stacks to the output collectors. Two caches save it from
repeating that work, one for resolved stacks (4,096 entries) and one for converted
frames (16,384 entries). Each cache clears when it reaches its limit.

The spool is temporary, and its disk use stays small even in a long capture. After each
batch, the output thread releases the storage it has read with
`fallocate(FALLOC_FL_PUNCH_HOLE)`: the file keeps its logical length but no longer
occupies those disk blocks. The price is that the spool cannot be replayed from the
start.

### Interrupting a recording

Because capture and output are separate, Ctrl+C can mean two things:

- The **first** interrupt stops capture and closes the recorder's events.
  If Chronon launched the target, it also kills the target and its descendants.
  The output thread consumes the remaining spool data to complete the profile.
- A **second** interrupt also cancels that drain.
  Chronon writes no output and leaves any existing destination file intact.

A capture that fails also writes no output and leaves an existing destination file
intact. A capture that succeeds without a single sample in the output is different:
Chronon writes no profile and removes an existing destination file, so that an old
profile cannot appear to be the new result.

---

## Kernel frames

Kernel frames are on by default and need two permissions: one to record them and one to
name them. A missing permission costs detail, but you still get a profile.

If the kernel refuses to open events with kernel frames enabled, Chronon retries with
`exclude_kernel` set and prints a warning with the current `perf_event_paranoid` value.
You get a user-space profile instead of no profile. `--kernel false` selects the same
user-space profile from the start.

| `perf_event_paranoid` | What a user without `CAP_PERFMON` can record |
|---|---|
| `3` or `4` | Nothing, on distribution kernels that add such a level (`3` on Debian and Android, `4` on Ubuntu) |
| `2` | User-space frames only. This is the upstream default |
| `1` | User-space and kernel frames of the user's own processes |
| `0` | Also CPU-wide events, which Chronon does not use |
| `-1` | Also raw tracepoints. The memory-lock limit on ring buffers no longer applies |

The `CAP_PERFMON` capability grants the same event access without a global sysctl
change, and is the better choice on a shared machine. It does not remove the memory-lock
limit. That needs `CAP_IPC_LOCK`.

!!! tip "Permission errors are not always about paranoia"
    A denial at the `mmap` step rather than the open step is a memory-lock
    problem. Chronon says so in the error, because the fix is different: raise
    `kernel.perf_event_mlock_kb` or lower
    `--native-stack-size` before you change `perf_event_paranoid`.

Recorded kernel frames still need names. The kernel has one address space for all
processes, and address randomization (KASLR) moves it at each boot. Chronon first reads
`/proc/kallsyms`, the symbol list of the running kernel, whose addresses already include
the current offset.

If permissions or `kptr_restrict` hide those addresses, Chronon tries the `System.map`
file of the running kernel, which usually only root can read, and adjusts its symbols
against known kernel code addresses. Frames that remain unresolved appear as `[kernel]`
with the raw address, as in the sample at the
[start of this page](#how-perf-mode-works), so the profile still shows their CPU cost.

---

## Reading the statistics

`--show-stats` prints what the recording actually did, which is the fastest way to tell
a thin profile from a broken one. The first three counters follow the samples through
the pipeline, so start by looking for a gap between them:

| Counter | Meaning | What a large value suggests |
|---|---|---|
| `Perf events` | Sample records the recorder saw | The raw supply from the kernel |
| `Decoded samples` | Records that became a stack in the spool | The gap from the line above is per-sample failure |
| `Output samples` | Samples that reached a collector | The gap from the line above indicates filtered samples |
| `Kernel lost events` | Records the kernel dropped | Draining is too slow. Lower `--rate` |
| `Excluded kernel samples` | Samples taken in kernel code while kernel frames are off | The target spends time in the kernel |
| `Missing PID samples`, `Missing TID samples` | Samples without a valid process or thread ID | Rare. Usually a task that was exiting |
| `Idle TID samples` | Samples with thread ID 0 | The idle task, or a task outside Chronon's PID namespace |
| `Missing timestamp samples` | Samples without a time | Rare. They cannot be put in order |
| `Empty stack samples` | Stacks that unwound to nothing | Registers or stack bytes were unusable |
| `Truncated stack markers` | Stacks whose unwind ended early | Deep stacks exceed the stack copy, at most 65,528 bytes, or unwind data is missing |
| `Ignored user callchain frames` | Kernel-walked user frames, discarded | Harmless. Chronon unwinds these itself |
| `Chronon filtered bad stacks` | Trampoline-only stacks removed | Expected in small numbers with Python perf support |
| `Native unwind issues` | Problems found while unwinding decoded samples | See the breakdown after this table |
| `Successful frame-pointer fallback steps` | Unwind steps DWARF could not do | Expected with Python perf support, because trampolines belong to no module. Otherwise, modules without usable `.eh_frame` |

A bar chart groups the native unwind issues by kind: missing registers, empty or
insufficient stack copies, and framehop unwind failures, which include no progress, null
return addresses, backward frame pointers, and arithmetic overflow. If many truncated
stacks appear together with many insufficient stack copies, the stacks are deeper than
the copy.

---

## Differences from the default engine

Perf mode trades some features of the default engine for kernel frames and CPU-time
sampling:

| Capability | Default engine | `--perf` |
|---|---|---|
| Wall-clock, CPU, GIL, and exception modes | Yes | CPU time only |
| Idle and blocked threads | Visible | Invisible |
| Per-thread GIL, GC, and CPU status flags | Yes | Every sample is on-CPU by construction |
| `--blocking` consistency control | Yes | Not needed. The registers and the stack come from one interrupt, so the [inconsistent reads](blocking-mode.md) of a moving target cannot occur |
| Python frames without cooperation | Yes | Requires [perf support](#turning-it-on) in the target |
| Kernel frames | No | Yes, with permission |
| Child processes (`--subprocesses`) | One file per child, or one merged file with `--merge` | One recording |
| Works on macOS | Yes | Linux only |

---

## Compared with `perf record`

`chronon run --perf` and `perf record -e cpu-clock --call-graph dwarf,65528` drive the
same kernel machinery: the same events, the same per-CPU rings, the same 64 KiB stack
copies, the same `/tmp/perf-<pid>.map`. They differ in when the unwind happens.
`perf record` writes the raw stack copies to `perf.data` and unwinds later, in
`perf report` or `perf script`. Chronon unwinds during capture and never writes a stack
copy anywhere. Deferring the unwind means less work during capture and keeps the raw
data for later analysis.

One measurement shows the effect of that choice. Both tools sampled CPython 3.14 with
stacks of approximately 50 frames on a 32-core x86-64 machine, for 10 seconds at 4,999
Hz with 64 KiB stack copies, and collected approximately 50,000 samples each:

| | `perf record` | `chronon run --perf` |
|---|---|---|
| Time to a finished profile | 11.7 s recording, then 1.9 s in `perf script` | 10.2 s, with nothing left to post-process |
| Bytes written | 3.3 GB of `perf.data` | 620 KB of output, and a spool reclaimed as it is read |
| Peak memory | 3.3 GB | 231 MB |

The workload script, the tool versions, the full command lines, and the Chronon output
format were not recorded, so use the table for the scale of the difference and measure
your own program for exact numbers.

!!! tip "Match the ring size when you compare"
    `perf record` defaults to a 512 KiB ring per CPU. Chronon uses 2 MiB.
    The smaller ring holds about eight samples with 64 KiB stacks and loses records at 4,999 Hz.
    In this comparison, it lost the main executable's `MMAP2` record, and the interpreter
    frames appeared as `[unknown]`.
    `perf record -m 512` gives `perf` the same 2 MiB.

### When to reach for `perf` instead

Use the system `perf` tool for machine-wide capture, instruction analysis with
`perf annotate`, `perf.data` files that you want to keep, or other event types, such as
cycles, cache misses, page faults, scheduler tracepoints, and branch records.

Use Chronon's perf mode to see CPU time across Python functions, C extensions, and
kernel code in one stack, to write directly to the formats that profile viewers read, or
to upload live.

---

## Summary

This is the whole path of a sample, from the event to the profile: the kernel copies the
registers and the stack into a ring buffer, the recorder thread unwinds them and writes
the frames to the spool file, and the output thread finds the names and writes the
profile.

### Where each piece of a frame comes from

| Frame kind | Source | Requirement |
|---|---|---|
| Python | `/tmp/perf-<pid>.map`, written by the interpreter | `-X perf` or `PYTHONPERFSUPPORT=1` in the target |
| Native user | DWARF unwind of the copied stack, symbolized from ELF and debug files | Nothing. `.eh_frame` is almost always present |
| JIT | GDB JIT registrations and generated ELF symbols, or non-`py::` perf-map entries | The runtime publishes supported JIT metadata |
| Kernel | The kernel's own callchain, symbolized from kallsyms or `System.map` | `--kernel` (the default) and enough permission |
| `<stack truncated>` | The unwind ended early | If you lowered `--native-stack-size`, raise it, up to 65,528 bytes |

### Event attributes Chronon uses

The `attr` argument of [`perf_event_open(2)`](#opening-the-events) describes the event.
These are the fields that shape a Chronon recording:

| Attribute | Value | Why |
|---|---|---|
| `type` / `config` | `PERF_TYPE_SOFTWARE` / `PERF_COUNT_SW_CPU_CLOCK` | CPU time with consistent user-stack capture |
| `freq` | `--rate`, clamped to the kernel cap | A rate per second of CPU time is easier to choose than a period |
| `sample_type` | `IP`, `TID`, `TIME`, `CALLCHAIN`, `REGS_USER`, `STACK_USER` | Everything needed to unwind offline |
| `exclude_kernel` | set with `--kernel false`, or when the kernel denies access | Kernel frames are on by default |
| `exclude_callchain_user` | always set | Chronon [unwinds user frames itself](#kernel-frames-and-user-frames) |
| `clockid` | `CLOCK_MONOTONIC` | One clock for the merge of per-CPU streams |
| `sample_id_all` | set | Non-sample records also carry a thread ID and a timestamp |
| `inherit` | threads, or children with `--subprocesses` | Follow tasks created after attach |
| `read_format` | `PERF_FORMAT_LOST` | Exact lost-record counts. This field needs Linux 6.0 |
| `mmap` / `mmap2` / `comm` / `task` | set | Learn about executable mappings, `execve`, `fork`, and `exit` |
| `enable_on_exec` | spawned targets only | Start counting exactly at `execve` |
| `wakeup_watermark` | ring capacity ÷ 8 | Wake the reader after a number of bytes instead of a number of records |

For the options themselves, see the
[CLI Reference](../guide/cli-reference.md#stack-options). For the unwinder that perf
mode shares with `--native`, continue with
[Native Stack Unwinding](native-unwinding.md).