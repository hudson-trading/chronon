---
description: "How --subprocesses finds child processes, starts a profiler for each one, and shuts them all down."
---

# Subprocess Tracking

Many Python applications spawn child processes: through
`multiprocessing`, `subprocess`, `concurrent.futures.ProcessPoolExecutor`,
or other mechanisms. With `--subprocesses`, Chronon finds these children and
starts a separate profiler for each one. This page calls the Chronon you started
the **root profiler** and the ones it starts **child profilers**. It explains how
the root profiler finds the target's children, starts and controls a child
profiler for each, and shuts them all down.

Each child profiler is a separate OS process with its own memory, its own
sampling loop, and its own output file. That costs one extra process for every
profiled child, but a crash or a slow attach in one child profiler does not
disturb the others, and a child profiler keeps sampling when the parent of its
target exits.

Here is one run, start to finish. `tree.py` starts four Python children and a
`sleep` command, and one of the Python children exits almost at once:

```console
$ chronon run --subprocesses -f stackcollapse -o y.txt -- python3.14 tree.py
● Running: python3.14 tree.py
● Attaching to process 2319531...
● Profiling (Ctrl-C to stop)...
● Subprocess tracking enabled (python attach; --mode wall; Python children only; grace 1.5s)
⚠ Subprocess 2319537 exited before Chronon could attach (python)
● Tracking subprocess 2319534 -> y.2319534.txt
● Tracking subprocess 2319535 -> y.2319535.txt
● Tracking subprocess 2319538 -> y.2319538.txt
● Attached subprocess 2319535 (python)
● Attached subprocess 2319538 (python)
● Attached subprocess 2319534 (python)
⚠ Subprocess 2319536 never became Python within 1500 ms (python)
● Shutting down 3 subprocess profiler(s)...
● Subprocess shutdown complete
● Subprocess summary: 5 discovered, 3 attached, 1 exited before attach, 1 never became Python
```

<figure class="chr-fig">
<svg viewBox="0 0 420 184" role="img" aria-labelledby="child-lifetimes-title child-lifetimes-desc">
  <title id="child-lifetimes-title">Three children and the looks of Chronon</title>
  <desc id="child-lifetimes-desc">Chronon looks for children at regular intervals. A look finds a long-lived child, which is attached and then sampled. The same look finds a short-lived child, which exits before Chronon can attach. A very short child starts and ends between two looks, so Chronon never sees it.</desc>
  <text class="t-start" x="4" y="21">Chronon looks</text>
  <path class="fig-line fig-line--faint" d="M84 40 H416"/>
  <path class="fig-line fig-line--accent fig-line--dash" d="M84 40 V180 M234 40 V180 M384 40 V180"/>
  <circle class="fig-dot" cx="84" cy="40" r="5"/>
  <circle class="fig-dot" cx="234" cy="40" r="5"/>
  <circle class="fig-dot" cx="384" cy="40" r="5"/>
  <text class="t-start" x="4" y="78.5">long-lived</text>
  <rect class="fig-mask" x="120" y="62" width="296" height="24" rx="3"/>
  <rect class="fig-box" x="120" y="62" width="296" height="24" rx="3"/>
  <rect class="fig-box fig-box--accent" x="296" y="62" width="120" height="24" rx="3"/>
  <text class="t-sm" x="267" y="78">attach</text>
  <text x="339" y="78.5">sampled</text>
  <text class="t-start" x="4" y="122.5">short-lived</text>
  <rect class="fig-mask" x="140" y="106" width="114" height="24" rx="3"/>
  <rect class="fig-box" x="140" y="106" width="114" height="24" rx="3"/>
  <text class="t-sm t-start" x="264" y="122">exited before attach</text>
  <text class="t-start" x="4" y="166.5">very short</text>
  <rect class="fig-box fig-box--muted" x="124" y="150" width="70" height="24" rx="3"/>
  <text class="t-sm t-start" x="264" y="166">never seen</text>
  <circle class="fig-dot" cx="234" cy="74" r="5"/>
  <circle class="fig-dot" cx="384" cy="74" r="5"/>
  <circle class="fig-dot" cx="234" cy="118" r="5"/>
</svg>
<figcaption>Chronon looks for children at intervals. One that starts and ends between two looks is not in the output at all.</figcaption>
</figure>

PID 2319537 is the short-lived child, and PID 2319536 is `sleep`. The following
sections explain the steps behind this output.

This page covers Chronon's normal sampler. In `--perf` mode, `--subprocesses` is
handled by perf child-process inheritance instead. To use the feature, start
with [How to profile subprocesses](../guide/how-to.md#how-to-profile-subprocesses).

---

## Child discovery

The root profiler reads a system-wide process table and follows parent links
to find every descendant of the target, including children behind non-Python
launchers. The table includes each process's PID, parent PID, process group,
and start time.

### On Linux

Chronon scans numeric entries in `/proc` and reads `/proc/<pid>/stat`.
It parses fields after the closing `)` of the command name, which may
itself contain spaces and parentheses.

### On macOS

Chronon reads `sysctl(KERN_PROC_ALL)`. Unlike `proc_pidinfo`, this also
reports zombies (processes that have exited but whose parent has not yet
collected their exit status), so Chronon can notice a child that exited before
attachment.

---

## The child process monitor

`ChildProcessMonitor` keeps a hash set of known PIDs. Each poll removes
PIDs absent from the current process table, follows parent links until
no further descendants are found, and returns newly discovered PIDs
in sorted order. The profiler and its helper processes are excluded.

If a launcher exits before a poll, the parent link from the process it started to
the target is lost, because the kernel gives that process a new parent: init (PID 1)
or, on Linux, an ancestor of the target that adopts orphans. Chronon can still
recognize the process if it has such a parent, is younger than the target, and is
in the same process group as the target or one of its known descendants.
Processes inherit the group of the process that started them unless they change
it. A process that leaves the process group before discovery can be missed, and
an unrelated process in the same group can be included.

---

## The tracker thread

The root profiler creates a dedicated background thread that drives the monitor.
It runs a simple loop:

1. Poll the monitor and add newly discovered PIDs to a pending queue.
2. Check every pending PID for a Python runtime (see filtering below).
3. Start a child profiler for each PID that is ready.
4. Sleep for the configured poll interval, or break immediately if a
   shutdown signal arrives.

**Python filtering.** By default, Chronon profiles only children that run
Python. Each pending PID has a **grace window** in which to load Python and
expose `_PyRuntime`. The window is three times `--startup-timeout`, and at least
1.5 seconds. A child that passes the check inside the window gets a child
profiler. One that exits first is reported as `exited before attach`, and one
that stays alive without exposing `_PyRuntime` is reported as `never became
Python`. With `--native-only` there is no check, and every child gets a child
profiler.

On Linux, a child started with `vfork` or `posix_spawn` is not ready
until it calls `exec`. Until then it runs on its parent's memory, and
a child profiler would capture the parent's stacks.

**Shutdown signaling.** The wait between polls also receives shutdown
signals, so the tracker thread stops as soon as the main profiling session ends
and does not sleep until the next poll.

---

## Spawning child profilers

For each child that passes the filter, the root profiler launches a new
`chronon run --pid <child_pid>` process.

### Configuration propagation

A child profiler inherits the capture and output options given to the root
profiler. The following table lists the main ones and the exceptions; the
[CLI Reference](../guide/cli-reference.md) describes each option.

| Flag | Propagated |
|------|-----------|
| `--format` | Yes; with `--merge`, child profilers write temporary binary files (spools), which the root profiler combines |
| `--binary-compression` | Yes, when the child profiler writes a binary profile |
| `--rate`, `--startup-timeout` | Yes |
| `--mode` | Yes. For merged Gecko output, child profilers use `--mode all` for the binary spools |
| `--native` / `--native-only` and the native stack and symbol options | Yes |
| `--blocking`, `--no-cache`, `--no-gc`, `--subinterpreters`, `--syscalls`, `--opcodes` | Yes |
| `--label` and the `--pyroscope-*` options | Yes. Pyroscope credentials travel in environment variables, so they do not appear in the process list |
| `--gecko-skip-idle` | Only for direct Gecko output. With `--merge`, the root profiler applies the filter during replay |
| `--show-stats` | No; the statistics describe the root profiler only |
| `--subprocesses` | No; the root profiler finds all descendants itself |
| `--poll-interval` | No; only the root profiler runs a tracker |

The stdin and stdout of a child profiler are redirected to null, except when
stdin carries the target's memory file, as the next section explains. stderr is
inherited, so the `Attached subprocess` lines and warnings from child profilers
reach your terminal.

### Access to the target on Linux

Many distributions set the Yama security module's `ptrace_scope` to 1, which lets
a process access only its own descendants
([Process Lifecycle](process-lifecycle.md#reading-another-processs-memory) lists
the other values). The targets descend from the root profiler but not from the
child profilers, so a child profiler could not read its target on its own.

The kernel makes this check when a process opens `/proc/<pid>/mem`, the file through
which it exposes the target's memory, and not again when the process reads from
the open file. The root profiler therefore opens the file and passes it to the
child profiler as stdin. A child profiler that can open the file itself ignores
the one it received and uses `process_vm_readv`.

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 420 212" role="img" aria-labelledby="shared-memory-file-title shared-memory-file-desc">
  <title id="shared-memory-file-title">How a child profiler gets the memory of its target</title>
  <desc id="shared-memory-file-desc">The child profiler may not open the memory of the child process. The root profiler opens it and passes the open file to the child profiler, which then reads the memory.</desc>
  <rect class="fig-box" x="4" y="4" width="160" height="78" rx="5"/>
  <text x="84" y="28">root profiler</text>
  <rect class="fig-box" x="4" y="130" width="160" height="78" rx="5"/>
  <text x="84" y="194">child profiler</text>
  <rect class="fig-box" x="288" y="4" width="128" height="204" rx="5"/>
  <text x="352" y="102">memory of the</text>
  <text x="352" y="120">child process</text>
  <g class="fig-in-1">
    <text x="225" y="48">opens</text>
    <path class="fig-line fig-line--accent" d="M164 57 H286.5" marker-end="url(#arrow-accent)"/>
  </g>
  <g class="fig-out-2">
    <text x="225" y="140">opens</text>
    <path class="fig-line" d="M164 155 H286.5" marker-end="url(#arrow)"/>
    <path class="fig-line fig-line--cross" d="M218 162 L232 148 M232 162 L218 148"/>
  </g>
  <g class="fig-in-4">
    <text x="225" y="146">reads</text>
    <path class="fig-line fig-line--accent" d="M134 155 H286.5" marker-end="url(#arrow-accent)"/>
  </g>
  <path class="fig-line fig-line--accent fig-in-2" d="M84 82 V128.5" marker-end="url(#arrow-accent)"/>
  <text class="fig-in-3 t-start" x="94" y="110.5">passes</text>
  <g class="fig-in-1"><g class="fig-move-2" style="--y:98px">
      <rect class="fig-mask" x="34" y="42" width="100" height="30" rx="5"/>
      <rect class="fig-box fig-box--accent" x="34" y="42" width="100" height="30" rx="5"/>
      <text x="84" y="61.5">open file</text>
  </g></g>
</svg>
<figcaption>The child profiler may not open the memory, but it can read through a file that the root profiler opened.</figcaption>
</figure>

This has two limits. A process that is re-parented to `init`, because the shell
that launched it exited, is no longer a descendant of the root profiler, which
then cannot open its memory. And the open file covers memory access only: with
`--blocking`, `--native`, `--native-only`, or `--syscalls`, child profilers need a
`ptrace_scope` of 0, `CAP_SYS_PTRACE`, or root.

### Output file naming

Each child profiler writes its own output file. The PID of its target is inserted
before the first extension in the root profiler's output path:

| Root profiler's output | Child PID | Child profiler's output |
|---------------|-----------|--------------|
| `profile.svg` | 1234 | `profile.1234.svg` |
| `output.gecko.json` | 1234 | `output.1234.gecko.json` |
| `profile` | 1234 | `profile.1234` |

### One root tracker

Child profilers do not track anything themselves, so a run has one tracker however
deep the process tree is:

<figure class="chr-fig">
<svg viewBox="0 0 400 194" role="img" aria-labelledby="process-trees-title process-trees-desc">
  <title id="process-trees-title">The target's process tree and Chronon's</title>
  <desc id="process-trees-desc">The target has a child, which has a child of its own. The root profiler samples the target and starts two child profilers, one for the child and one for the grandchild.</desc>
  <text class="t-title t-start" x="12" y="18">TARGET</text>
  <text class="t-title t-start" x="214" y="18">CHRONON</text>
  <path class="fig-line" d="M26 72 V111 H40 M54 130 V169 H68"/>
  <path class="fig-line fig-line--accent" d="M336 72 V111 H319.5" marker-end="url(#arrow-accent)"/>
  <path class="fig-line fig-line--accent" d="M336 111 V169 H319.5" marker-end="url(#arrow-accent)"/>
  <text class="t-sm t-start" x="344" y="96">starts</text>
  <rect class="fig-box" x="12" y="34" width="140" height="38" rx="5"/>
  <text x="82" y="57.5">your program</text>
  <rect class="fig-box" x="40" y="92" width="112" height="38" rx="5"/>
  <text x="96" y="115.5">child</text>
  <rect class="fig-box" x="68" y="150" width="84" height="38" rx="5"/>
  <text x="110" y="173.5">grandchild</text>
  <rect class="fig-box" x="214" y="34" width="140" height="38" rx="5"/>
  <text x="284" y="57.5">root profiler</text>
  <rect class="fig-box" x="214" y="92" width="104" height="38" rx="5"/>
  <text x="266" y="115.5">child profiler</text>
  <rect class="fig-box" x="214" y="150" width="104" height="38" rx="5"/>
  <text x="266" y="173.5">child profiler</text>
  <path class="fig-line" d="M214 53 H153.5" marker-end="url(#arrow)"/>
  <path class="fig-line" d="M214 111 H153.5" marker-end="url(#arrow)"/>
  <path class="fig-line" d="M214 169 H153.5" marker-end="url(#arrow)"/>
  <text class="t-sm" x="184" y="45">samples</text>
  <text class="t-sm" x="184" y="103">samples</text>
  <text class="t-sm" x="184" y="161">samples</text>
</svg>
<figcaption>The target's processes nest, but the root profiler starts every child profiler itself, even for the grandchild.</figcaption>
</figure>

### Runtime control

With `--control`, you can pause, resume, or snapshot a running capture, and the
root profiler passes each command on to the child profilers. Each of them binds a
Unix socket in the root profiler's control directory. The root profiler sends
`snapshot`, `enable`, and `disable` to those sockets in parallel, and its reply
counts the acknowledgements and failures. Child profilers write their own
snapshots; with `--merge`, the root profiler combines their binary spools after
every child profiler has answered or failed.

Before the root profiler pauses or resumes, it atomically writes the requested
state to the control directory. A child profiler reads that state once, after it
binds its socket and before it samples, so one that started too late to receive
the command still starts in the new state. On a pause, the root profiler also
releases any target threads it has stopped before it waits for the replies.

---

## Shutdown sequence

Profiling ends when the target exits, the duration expires, or the
user presses Ctrl+C. The tracker thread then leaves its loop and returns the
list of child profilers, which the root profiler shuts down in three phases:

**1. Signal.** Every child profiler that is still running receives `SIGINT`, just
as if you had pressed Ctrl+C. It stops sampling and writes its output file.

**2. Wait.** The root profiler checks the child profilers every 100 ms, up to a
deadline of **30 seconds**.

**3. Force kill.** Any child profiler still running at the deadline is killed with
`SIGKILL`, so a stuck one cannot keep the root profiler waiting forever.

Child profilers remove their sockets on exit; the root profiler removes the
control directory after shutdown.

---

## Reporting outcomes

A child can go unprofiled for several reasons, and each one calls for a different
fix. Chronon therefore counts each child under one outcome and prints the counts
at the end of the run:

| Category | Meaning |
|----------|---------|
| **discovered** | Total number of children the tracker observed |
| **attached** | Children that were profiled: all discovered children except those in the rows below |
| **exited before attach** | The child died before its child profiler finished attaching |
| **never became Python** | Stayed alive past the grace window without exposing `_PyRuntime` |
| **failed to attach** | The child profiler could not start or attach (permissions, ptrace conflict, etc.), or profiling ended while the child was still pending |

The last two appear in the summary only when they are not zero. If children exit
before attach, a shorter `--poll-interval` finds them sooner. If a child should
have become Python but did not, raise `--startup-timeout`, which also lengthens
the grace window.

A child that exits early or fails to attach also causes a warning with its PID
and the reason. If a child profiler was already running for it, that profiler
prints the warning, and its exit code tells the root profiler which count to
increase:

| Exit code | Meaning |
|-----------|---------|
| `40` | The target process disappeared before attach completed |
| `42` | The attach itself failed (the target was alive but unprofileable) |

---

## Design constraints

**Discovery capacity.** The tracker skips discovery polls while at least
100 child profilers are running. Those that have exited no longer count toward
that threshold. The check happens before each poll, so one poll that finds many
children can still exceed it.

**Independent instances.** Child profilers share no memory with each other or with
the root profiler. They communicate through control sockets, the state file in the
control directory, and the spools of `--merge`.

**Default poll interval.** The default discovery interval in the CLI is
500 ms. Lower values detect short-lived children more reliably but
increase the frequency of `/proc` scans or `sysctl` calls.

## See also

- [Guide: How-To Guides](../guide/how-to.md#how-to-profile-subprocesses)
- [Guide: CLI Reference](../guide/cli-reference.md)
- [Sampling Python](sampling-python.md)
