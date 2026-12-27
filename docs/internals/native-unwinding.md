---
description: "How Chronon stops a thread, reads its registers and stack, and reconstructs the C, C++, and Rust call chain."
---

# Native Stack Unwinding

By default, Chronon records Python functions only. When one of them calls into
a C library, the profile stops at that call. The following program sorts an
array with `qsort` from the C library, which calls back into Python to compare
two items:

```python title="sort.py"
import ctypes
import random, time

INT_P = ctypes.POINTER(ctypes.c_int)
COMPARE = ctypes.CFUNCTYPE(ctypes.c_int, INT_P, INT_P)
libc = ctypes.CDLL(None)

def compute(a, b):
    return a[0] - b[0]

def process(values):
    array = (ctypes.c_int * len(values))(*values)
    libc.qsort(array, len(values), ctypes.sizeof(ctypes.c_int), COMPARE(compute))

def main():
    end = time.perf_counter() + 3
    while time.perf_counter() < end:
        process(random.sample(range(100_000), 5_000))

main()
```

These are the two hottest stacks of a default capture on Linux, with the
outermost function first and the number of samples last:

```console
$ chronon run -f stackcollapse -o sort.txt -- python sort.py
<module> (sort.py:20);main (sort.py:18);process (sort.py:13) 211
<module> (sort.py:20);main (sort.py:18);process (sort.py:13);compute (sort.py:9) 64
```

Most samples end at line 13, and nothing says what happens there. With
`--native`, the same call opens up. This is one of the stacks, with one frame per
line and the outermost first:

```console
$ chronon run --native -f stackcollapse -o sort.txt -- python sort.py
<module> (sort.py:20)
main (sort.py:18)
process (sort.py:13)
_GI___qsort_r [libc.so.6:413]
qsort_r_malloc [libc.so.6:385]
qsort_r_mergesort [libc.so.6:368]
msort_with_tmp [libc.so.6:202]
msort_with_tmp [libc.so.6:222]
compute (sort.py:9) 6
```

Between `process` and `compute` are the C functions that connect them. The first,
`_GI___qsort_r`, is what glibc calls `qsort` internally. It is a merge sort, and
`msort_with_tmp` calls itself for each half of the array. A profile like this,
with Python and native frames in the order in which they called each other, is a
**hybrid profile**.

This page explains how Chronon obtains the native half: how it stops a thread,
copies its CPU registers and stack memory, and works out the chain of callers.
It is written for users who want to understand what `--native` does to their
program and for contributors to the native engine. Two companion pages cover the
next stages:

- [Modules and Symbols](modules-and-symbols.md) turns addresses into binaries,
  function names, and source lines.
- [Hybrid Merging](hybrid-merging.md) combines the native and Python stacks.

!!! note "Scope"
    This page covers the `--native` and `--native-only` modes on Linux and
    macOS. The default Python-only mode is documented in
    [Sampling Python](sampling-python.md), and Linux `perf` sampling in
    [Sampling with `--perf`](perf-mode.md).

---

## Two kinds of call stacks

A running Python program has **two call stacks**. The interpreter keeps one for
Python calls, in its own data structures. The CPU keeps the other for machine
code.

### The Python call stack

CPython represents each active Python call with a `_PyInterpreterFrame`
structure in process memory. Each frame points to its caller, so together they
form a linked list. A Python traceback prints that list:

```
File "sort.py", line 20, in <module>
File "sort.py", line 18, in main
File "sort.py", line 13, in process
```

Chronon's default mode follows the list in the target's memory (see
[Walking the call stack](sampling-python.md#walking-the-call-stack)). It only
reads, so it does not need to stop the process.

### The hardware call stack

The CPU executes **machine code** and knows nothing about Python frames. When
one machine-code function calls another, the return address goes into a register
or into a memory region called **the stack**, as defined by the instruction set.

While Python code runs, that machine code is the interpreter: C functions such
as `_PyEval_EvalFrameDefault`, `PyObject_Call`, and `cfunction_call`. The Python
call stack is a data structure that this C code maintains.

### Why you need both

The native stack alone does not identify Python functions. While `process` runs,
it shows `_PyEval_EvalFrameDefault`, the C function that evaluates Python code,
or the tail-call handlers that replace it in some recent CPython builds. One
frame of it can run several Python functions, and it names none of them.

The Python stack has the opposite gap. When your code calls a C extension, it
shows the Python function that made the call and nothing of what follows: memory
allocation, system calls, and calls to other C functions are invisible.

<figure class="chr-fig">
<svg viewBox="0 0 420 290" role="img" aria-labelledby="two-stacks-title two-stacks-desc">
  <title id="two-stacks-title">One thread and its two stacks</title>
  <desc id="two-stacks-desc">The Python stack holds compute, process, main and module, and has nothing between compute and process. The native stack holds an eval loop frame for compute, msort_with_tmp, qsort, one eval loop frame for process, main and module together, and Py_RunMain.</desc>
  <text class="t-title" x="104" y="18">PYTHON STACK</text>
  <text class="t-title" x="316" y="18">NATIVE STACK</text>
  <text class="t-sm" x="104" y="38">newest</text>
  <text class="t-sm" x="316" y="38">newest</text>
  <rect class="fig-panel" x="8" y="46" width="192" height="34"/>
  <text class="t-mono" x="104" y="67.5">compute</text>
  <rect class="fig-panel" x="220" y="46" width="192" height="34"/>
  <text class="t-mono" x="316" y="67.5">eval loop</text>
  <rect class="fig-panel" x="8" y="148" width="192" height="34"/>
  <text class="t-mono" x="104" y="169.5">process</text>
  <rect class="fig-panel" x="8" y="182" width="192" height="34"/>
  <text class="t-mono" x="104" y="203.5">main</text>
  <rect class="fig-panel" x="8" y="216" width="192" height="34"/>
  <text class="t-mono" x="104" y="237.5">&lt;module&gt;</text>
  <rect class="fig-panel" x="220" y="148" width="192" height="102"/>
  <text class="t-mono" x="316" y="203.5">eval loop</text>
  <rect class="fig-panel" x="220" y="250" width="192" height="34"/>
  <text class="t-mono" x="316" y="271.5">Py_RunMain</text>
  <rect class="fig-box fig-box--muted" x="8" y="80" width="192" height="68"/>
  <text class="t-sm" x="104" y="118.5">the C calls are missing</text>
  <rect class="fig-box fig-box--accent" x="220" y="80" width="192" height="34"/>
  <text class="t-mono" x="316" y="101.5">msort_with_tmp</text>
  <rect class="fig-box fig-box--accent" x="220" y="114" width="192" height="34"/>
  <text class="t-mono" x="316" y="135.5">qsort</text>
</svg>
<figcaption>The two stacks of <code>sort.py</code> at the same moment, simplified. <code>--native</code> adds the highlighted frames.</figcaption>
</figure>

Hybrid capture reads both stacks and puts the native functions where they belong
between the Python ones.

---

## How the CPU tracks function calls

To read the hardware call stack, Chronon relies on what the CPU does when one
function calls another. The details differ between x86-64 and AArch64, but both
must solve the same problem: remember where to continue when the called function
returns.

### On x86-64

When a function calls another function, the CPU executes a `CALL`
instruction. This does two things:

1. **Pushes the return address onto the stack.** The return address is the
   address of the instruction *after* the `CALL`, the place execution
   will resume when the called function returns.
2. **Jumps to the target function.**

When the called function finishes, it executes a `RET` instruction, which
pops the return address off the stack and jumps back to it.

The stack grows toward lower addresses, and the register **RSP** holds the
address of its newest entry. The stack is therefore a record of the call chain.
In a C program where `main` calls `process`, which calls `compute`, it looks like
this:

<figure class="chr-fig">
<svg viewBox="16 0 398 258" role="img" aria-labelledby="machine-stack-title machine-stack-desc">
  <title id="machine-stack-title">Return addresses on the x86-64 stack</title>
  <desc id="machine-stack-desc">From low to high addresses: the locals of compute, where RSP points, a return address into process, the locals of process, a return address into main, and the locals of main.</desc>
  <text x="230" y="22">low addresses</text>
  <rect class="fig-panel" x="100" y="34" width="260" height="34"/>
  <rect class="fig-panel" x="100" y="112" width="260" height="34"/>
  <rect class="fig-panel" x="100" y="190" width="260" height="34"/>
  <text x="230" y="55.5">locals of compute</text>
  <rect class="fig-box fig-box--accent" x="100" y="68" width="260" height="34"/>
  <text x="230" y="89.5">return address, into process</text>
  <text x="230" y="133.5">locals of process</text>
  <rect class="fig-box fig-box--accent" x="100" y="146" width="260" height="34"/>
  <text x="230" y="167.5">return address, into main</text>
  <text x="230" y="211.5">locals of main</text>
  <text x="230" y="246">high addresses</text>
  <text class="t-mono t-end" x="48" y="55.5">RSP</text>
  <path class="fig-line" d="M56 51 H98.5" marker-end="url(#arrow)"/>
</svg>
<figcaption>The unwinder has to find the highlighted return addresses. The innermost function is at the top.</figcaption>
</figure>

Each return address identifies a caller, so all of them together give the
complete call chain. Finding them one after the other is called **stack
unwinding**.

### On AArch64 (ARM64)

On AArch64, `BL` (Branch with Link) stores the return address in the **Link
Register** (LR, also called x30), and `RET` jumps to the address in LR. A leaf
function, which makes no further calls, can leave the address there and return
without touching the stack.

A function that does make calls must first save LR, because the next `BL`
overwrites it. The start of the function, its **prologue**, stores the value on
the stack, and the **epilogue** restores it before the return.

An AArch64 stack therefore holds a chain of saved return addresses, as on
x86-64, except that the newest one can still be in LR. The unwinder reads LR
together with the other registers and uses it for the first frame when needed.

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 420 130" role="img" aria-labelledby="link-register-title link-register-desc">
  <title id="link-register-title">Why a function saves LR before it calls another</title>
  <desc id="link-register-desc">The call bl process puts the return address into main in LR. The function process saves it on the stack. Then bl compute overwrites LR with the return address into process, and the one into main is still on the stack.</desc>
  <text class="t-end" x="209" y="25.5">LR</text>
  <text class="t-end" x="209" y="113.5">stack</text>
  <rect class="fig-panel" x="4" y="4" width="162" height="34"/>
  <text class="t-mono t-start" x="16" y="25.5">bl process</text>
  <text class="t-sm t-end" x="158" y="25.5">in main</text>
  <rect class="fig-panel" x="4" y="48" width="162" height="34"/>
  <text class="t-start" x="16" y="69.5">save LR</text>
  <text class="t-sm t-end" x="158" y="69.5">in process</text>
  <rect class="fig-panel" x="4" y="92" width="162" height="34"/>
  <text class="t-mono t-start" x="16" y="113.5">bl compute</text>
  <text class="t-sm t-end" x="158" y="113.5">in process</text>
  <rect class="fig-ring fig-only-1" x="4" y="4" width="162" height="34"/>
  <rect class="fig-ring fig-only-2" x="4" y="48" width="162" height="34"/>
  <rect class="fig-ring fig-in-3" x="4" y="92" width="162" height="34"/>
  <rect class="fig-box fig-box--muted" x="216" y="4" width="200" height="34"/>
  <rect class="fig-box fig-box--muted" x="216" y="92" width="200" height="34"/>
  <g class="fig-in-1">
    <rect class="fig-mask" x="216" y="4" width="200" height="34"/>
    <rect class="fig-box fig-box--accent" x="216" y="4" width="200" height="34"/>
  </g>
  <g class="fig-out-3"><g class="fig-in-1">
      <text x="316" y="25.5">return address, into main</text>
  </g></g>
  <g class="fig-in-3">
    <text x="316" y="25.5">return address, into process</text>
  </g>
  <g class="fig-only-2">
    <path class="fig-line fig-line--accent" d="M316 38 V90.5" marker-end="url(#arrow-accent)"/>
  </g>
  <g class="fig-in-2">
    <rect class="fig-mask" x="216" y="92" width="200" height="34"/>
    <rect class="fig-box fig-box--accent" x="216" y="92" width="200" height="34"/>
    <text x="316" y="113.5">return address, into main</text>
  </g>
</svg>
<figcaption>The second call overwrites LR, so <code>process</code> saves its own return address first.</figcaption>
</figure>

### The frame pointer chain

Many compilers also maintain a **frame pointer**, a register that points
to a fixed position in the current stack frame. On x86-64 this is **RBP**.
On AArch64 it is **FP** (x29). When a function sets up its stack frame, it
saves the *caller's* frame pointer and sets the frame pointer to the current
position. This creates a linked list through the stack:

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 420 322" role="img" aria-labelledby="frame-pointers-title frame-pointers-desc">
  <title id="frame-pointers-title">Following the frame pointers to the callers</title>
  <desc id="frame-pointers-desc">The stack of compute, process and main. RBP leads to the saved RBP of compute, and the return address next to it names process. The saved RBP leads to the saved RBP of process, and the return address next to that one names main.</desc>
  <rect class="fig-panel" x="84" y="28" width="174" height="28"/>
  <rect class="fig-panel" x="84" y="56" width="174" height="32"/>
  <rect class="fig-panel" x="84" y="88" width="174" height="32"/>
  <rect class="fig-panel" x="84" y="126" width="174" height="28"/>
  <rect class="fig-panel" x="84" y="154" width="174" height="32"/>
  <rect class="fig-panel" x="84" y="186" width="174" height="32"/>
  <rect class="fig-panel" x="84" y="224" width="174" height="28"/>
  <rect class="fig-panel" x="84" y="252" width="174" height="32"/>
  <rect class="fig-panel" x="84" y="284" width="174" height="32"/>
  <text class="t-off" x="171" y="304.5">return address</text>
  <text class="t-sm" x="171" y="46.5">compute's locals</text>
  <text x="171" y="76.5">saved RBP</text>
  <text class="t-sm" x="171" y="144.5">process's locals</text>
  <text x="171" y="174.5">saved RBP</text>
  <text class="t-sm" x="171" y="242.5">main's locals</text>
  <text x="171" y="272.5">saved RBP</text>
  <text x="171" y="108.5">return address</text>
  <text x="171" y="206.5">return address</text>
  <text class="t-mono t-start" x="4" y="66.5">RBP</text>
  <path class="fig-line" d="M32 62 H82.5" marker-end="url(#arrow)"/>
  <text class="t-title" x="368" y="16">CALL CHAIN</text>
  <text class="t-mono t-start" x="272" y="46.5">RIP</text>
  <path class="fig-line" d="M298 42 H320.5" marker-end="url(#arrow)"/>
  <rect class="fig-box fig-box--accent" x="322" y="28" width="92" height="28"/>
  <text class="t-mono" x="368" y="46.5">compute</text>
  <g class="fig-in-1">
    <rect class="fig-box fig-box--accent" x="84" y="88" width="174" height="32"/>
    <text x="171" y="108.5">return address</text>
    <path class="fig-line fig-line--accent" d="M258 104 H320.5" marker-end="url(#arrow-accent)"/>
    <rect class="fig-box fig-box--accent" x="322" y="90" width="92" height="28"/>
    <text class="t-mono" x="368" y="108.5">process</text>
  </g>
  <g class="fig-in-2">
    <path class="fig-line" d="M84 82 H54 V160 H82.5" marker-end="url(#arrow)"/>
  </g>
  <g class="fig-in-3">
    <rect class="fig-box fig-box--accent" x="84" y="186" width="174" height="32"/>
    <text x="171" y="206.5">return address</text>
    <path class="fig-line fig-line--accent" d="M258 202 H320.5" marker-end="url(#arrow-accent)"/>
    <rect class="fig-box fig-box--accent" x="322" y="188" width="92" height="28"/>
    <text class="t-mono" x="368" y="206.5">main</text>
  </g>
  <g class="fig-in-4">
    <path class="fig-line" d="M84 180 H54 V258 H82.5" marker-end="url(#arrow)"/>
  </g>
</svg>
<figcaption>Next to each saved RBP is a return address, and it names the next caller.</figcaption>
</figure>

To unwind the stack, follow the chain. The frame pointer leads to the caller's
saved frame pointer, and the return address is next to it. Each step costs two
memory reads. The first function, `compute` here, comes from the instruction
pointer (RIP).

Many x86-64 release builds **omit frame pointers** with `-fomit-frame-pointer`.
x86-64 has only 16 general-purpose registers, and a dedicated frame pointer takes
one of them, which can force values into memory in code that needs many
registers. In these builds RBP holds ordinary values and the chain does not
exist, so the unwinder needs [another source of
information](#strategy-2-dwarf-unwinding).

!!! info "Frame pointers in system packages"
    Several Linux distributions, such as Fedora and Ubuntu 24.04+, build system packages
    with `-fno-omit-frame-pointer` to make profiling easier.
    On AArch64, the ABI conventions normally preserve frame pointers.

---

## Why we must stop the target

In Python-only mode, Chronon reads memory while the target's threads keep running
(see [Reading another process's memory](process-lifecycle.md#reading-another-processs-memory)).
That works because the Python call stack is in ordinary memory, which
`process_vm_readv` can copy at any time. A native stack needs two things that
cannot be read this way:

- **CPU registers are per-thread hardware state.** They are not in the target's
  memory, so `process_vm_readv` cannot reach them. The operating system saves
  them when it suspends a thread, and only then can another process read them.

- **The stack changes constantly.** Every call and return changes return
  addresses, saved registers, and local variables. If the thread runs between two
  reads, the registers describe one moment and the stack another. The unwinder
  then follows invalid addresses or produces a call stack that never existed.

<figure class="chr-fig">
<svg viewBox="0 0 420 214" role="img" aria-labelledby="two-moments-title two-moments-desc">
  <title id="two-moments-title">Registers and stack from two different moments</title>
  <desc id="two-moments-desc">Chronon reads the registers while compute runs, called by process and main. The thread runs on. Chronon reads the stack while write runs, called by report and main. The result is compute, called by report and main, which never existed.</desc>
  <text class="t-title" x="60" y="18">FIRST</text>
  <text class="t-title" x="210" y="18">LATER</text>
  <text class="t-title" x="360" y="18">RESULT</text>
  <text x="60" y="40">read registers</text>
  <text x="210" y="40">read stack</text>
  <rect class="fig-box fig-box--accent" x="4" y="56" width="112" height="38"/>
  <text class="t-mono" x="60" y="79.5">compute</text>
  <rect class="fig-box fig-box--muted" x="4" y="100" width="112" height="38"/>
  <text class="t-mono t-off" x="60" y="123.5">process</text>
  <rect class="fig-box fig-box--muted" x="4" y="144" width="112" height="38"/>
  <text class="t-mono t-off" x="60" y="167.5">main</text>
  <rect class="fig-box fig-box--muted" x="154" y="56" width="112" height="38"/>
  <text class="t-mono t-off" x="210" y="79.5">write</text>
  <rect class="fig-box fig-box--accent" x="154" y="100" width="112" height="38"/>
  <text class="t-mono" x="210" y="123.5">report</text>
  <rect class="fig-box fig-box--accent" x="154" y="144" width="112" height="38"/>
  <text class="t-mono" x="210" y="167.5">main</text>
  <rect class="fig-box fig-box--accent" x="304" y="56" width="112" height="38"/>
  <text class="t-mono" x="360" y="79.5">compute</text>
  <rect class="fig-box fig-box--accent" x="304" y="100" width="112" height="38"/>
  <text class="t-mono" x="360" y="123.5">report</text>
  <rect class="fig-box fig-box--accent" x="304" y="144" width="112" height="38"/>
  <text class="t-mono" x="360" y="167.5">main</text>
  <text x="135" y="123.5">+</text>
  <text x="285" y="123.5">=</text>
  <text class="t-warn" x="360" y="204">never existed</text>
</svg>
<figcaption>The thread ran on between the two reads, so <code>report</code> appears to call <code>compute</code>.</figcaption>
</figure>

Chronon therefore stops the thread briefly, reads its registers and stack as one
consistent snapshot, and resumes it. The rest of this page calls this the
**stop-read-resume cycle**.

---

## Controlling the target process

The operating system lets one process stop, inspect, and resume another. GDB and
LLDB use the same interfaces for interactive debugging. A profiler has to use
them many times per second, so it keeps each stop as short as possible.

### On Linux: ptrace

On Linux, process control uses the **ptrace** system call. Chronon attaches once,
at the start, and then stops threads only when it needs a sample. This pattern is
called **seize-once**:

**1. Seize the threads.**

When native profiling starts, Chronon calls `ptrace(PTRACE_SEIZE)` on each
thread in the target process. This attaches to the thread without stopping it.

!!! info "Why seize instead of attach?"
    The older `PTRACE_ATTACH` sends a `SIGSTOP` to the target, which is
    visible to the process and can interfere with its own signal handling.
    With `PTRACE_SEIZE`, the thread receives no signal, and the profiler can
    interrupt it later on demand.

**2. Stop a thread when a sample is needed.**

For each sample, Chronon calls `ptrace(PTRACE_INTERRUPT)`, which halts the thread
without a signal, and waits up to 1 ms for the stop to take effect. A thread that
is blocked in the kernel can take longer. Its request then stays pending: Chronon
takes no stack from that thread and checks the same request again at the next
sample.

**3. Read the thread's state.**

While the thread is stopped, Chronon reads its [registers](#reading-registers)
and [stack memory](#reading-the-stack).

**4. Resume the thread.**

`ptrace(PTRACE_CONT)` resumes the thread. If a signal arrived in the meantime,
such as a `SIGSTOP` from another process, Chronon delivers it at this point.

!!! tip "Group stops"
    A signal such as `SIGSTOP` or `SIGTSTP` puts the whole process into a group
    stop, and `PTRACE_CONT` would wrongly wake it. Chronon uses `PTRACE_LISTEN`
    there, which leaves the thread stopped.

**Thread discovery.** Chronon first seizes the main thread, then every other
thread listed in `/proc/<pid>/task/`. During capture, it rescans that directory
at most once every 10 ms and seizes the threads that are new. Each scan sees only
the threads present at that instant. Before Chronon detaches, it turns discovery
off for good, so no thread is seized again.

If the first scan fails, Chronon cannot attach and stops with an error. A later
scan is more tolerant: it continues past entries that it cannot read and reports a
partial failure, the attached threads stay usable, and the next scheduled scan
tries again.

**Thread state tracking.** Each traced thread is in one of these states:

| State | Meaning |
|-------|---------|
| **Running** | Thread executes normally |
| **PendingStop** | `PTRACE_INTERRUPT` was sent, but the stop has not been observed yet |
| **Stopped (Interrupted)** | Profiler explicitly stopped the thread via `PTRACE_INTERRUPT` |
| **Stopped (GroupStop)** | Thread is in a group stop (`SIGSTOP`, `SIGTSTP`, etc.) |
| **Stopped (Signal)** | Thread received a signal while being traced |
| **Stopped (Trap)** | Trap or ptrace event stop, such as the one reported on `exec` |

### On macOS: Mach ports

macOS offers the same operations through the Mach microkernel, which represents
processes and threads as **ports**:

**1. Obtain a task port.** `task_for_pid(pid)` returns a Mach port handle
that represents the target process (called a "task" in Mach terminology).
This requires root or an appropriate debugger entitlement (for example,
`com.apple.security.cs.debugger`).

**2. Enumerate threads.** `task_threads(task_port)` returns an array of
Mach thread ports, one per thread in the task. Chronon calls it again on
subsequent samples to discover newly created threads.

**3. Stop and resume.** `thread_suspend(thread_port)` stops a single
thread. `thread_resume(thread_port)` lets it continue. Each thread
maintains a suspend count: suspension increments it and resume decrements it.
The thread can execute only when the count reaches zero.

**4. Read registers.** `thread_get_state()` fills an architecture-specific
register struct (`x86_thread_state64_t` on Intel Macs or
`arm_thread_state64_t` on Apple Silicon). Its "flavor" parameter selects
the register set: `x86_THREAD_STATE64` or `ARM_THREAD_STATE64`.

**5. Read memory.** `mach_vm_remap()` maps pages of the target's stack into
the profiler, which copies the bytes from there. Python structures are read with
`mach_vm_read_overwrite()`, the equivalent of `process_vm_readv` on Linux: a
single call that copies a region of the target's address space without file I/O.

---

## Reading registers

Once a thread is stopped, Chronon reads its registers. Three or four of them
matter most, because they say where execution is and where the stack is.

### x86-64 registers

| Register | Name | What the unwinder uses it for |
|----------|------|-------------------------------|
| **RIP** | Instruction Pointer | The instruction address at capture time. It identifies the function that the thread is in, the innermost frame of the call stack. |
| **RSP** | Stack Pointer | The address of the top of the hardware stack. The unwinder starts reading stack memory from here. |
| **RBP** | Base Pointer | When frame pointers are present, this points to the slot in the current frame that holds the caller's saved RBP. The return address is next to it. Without frame pointers, RBP is an ordinary register, but [unwind rules](#strategy-2-dwarf-unwinding) can still refer to it. |

On Linux, `ptrace(PTRACE_GETREGS)` fills a `user_regs_struct` with all
general-purpose registers. On macOS, `thread_get_state()` with
`x86_THREAD_STATE64` returns the equivalent. Chronon keeps the remaining
general-purpose registers too, because an unwind rule can refer to any of them.

### AArch64 registers

| Register | Name | What the unwinder uses it for |
|----------|------|-------------------------------|
| **PC** | Program Counter | Same role as RIP: the current instruction address. |
| **SP** | Stack Pointer | Same role as RSP: the top of the stack. |
| **FP** (x29) | Frame Pointer | Points to the current frame record: the caller's saved FP, followed by the saved LR. Most AArch64 code maintains it. |
| **LR** (x30) | Link Register | The return address of the current function, until the prologue saves it on the stack. The unwinder needs it for the first frame. |

On Linux, these come from `ptrace(PTRACE_GETREGSET)`, and on macOS from
`thread_get_state()` with `ARM_THREAD_STATE64`.

!!! warning "Pointer Authentication on Apple Silicon"
    On Apple Silicon, the unused upper bits of a pointer can hold a **Pointer Authentication
    Code** (PAC).
    The CPU signs pointers before it stores them and checks the signature when it loads
    them, which helps to detect corrupted pointers.
    The signature is not part of the address, so Chronon has to remove it before it uses the
    pointer.

    It does so when it starts to unwind the captured registers. The
    `machdep.virtual_address_size` sysctl says how many bits are real address
    bits (typically 47), and Chronon masks off the rest. PC and LR can both carry
    a signature, so both are stripped. SP and FP are not signed on current
    hardware.

    Linux on AArch64 can use PAC too. There, Chronon reads the mask from the
    kernel with `PTRACE_GETREGSET` and `NT_ARM_PAC_MASK`.

The rest of the capture pipeline works with one type, whatever the operating
system:

```
CapturedRegs::X86_64  { rip, rsp, rbp, rax, rbx, rcx, rdx, rsi, rdi, r8..r15 }
CapturedRegs::Aarch64 { pc, sp, fp, lr }
```

---

## Reading the stack

The registers say *where* the stack is. The return addresses that the unwinder
follows are in the stack memory itself, so Chronon copies that memory too.

The copy starts at the stack pointer (RSP on x86-64, SP on AArch64) and goes
toward higher addresses, from the innermost function to its callers. By default
it is at most **128 KiB**. `--native-stack-size` changes the limit.

!!! tip "Stack size trade-off"
    A larger snapshot reaches further up a deep call stack but costs more time
    per sample. Extremely deep recursion or functions with very large arrays on
    the stack can need more than the default.

### On Linux

Chronon copies the stack with one `process_vm_readv(2)` call, the same call that
it uses for Python frames and metadata. `CHRONON_MEMORY_READER=proc-mem` makes all
these reads use `/proc/<pid>/mem` instead.

The requested region can extend past the end of the stack into an unmapped page,
and then the full read fails. Chronon retries page by page from the stack pointer
and keeps everything up to the first page that it cannot read.

### On macOS

Chronon maps the target's stack into its own address space with
`mach_vm_remap()` and copies the bytes from the mapping. It works one page at a
time and stops at the first unreadable page. Consecutive captures reuse the
pages that are already mapped.

---

## Unwinding: reconstructing the call chain

With the registers and the stack in hand, Chronon can **unwind**: find the return
address of the current frame, which identifies the caller, then work out what the
registers contained *in the caller*, and repeat from there. Each round peels one
layer off the call stack.

The difficult part is to know where the return address and the caller's registers
are. There are two strategies. Chronon tries the second one first, because it is
accurate at every instruction, and falls back to frame pointers. The simpler one
comes first here.

### Strategy 1: frame pointer unwinding

In a binary compiled with frame pointers (`-fno-omit-frame-pointer`), the frame
pointer register (RBP on x86-64, FP on AArch64) leads to both values, as
[described earlier](#the-frame-pointer-chain):

1. Read the saved frame pointer and the return address at the location
   that the current frame pointer points to.
2. The return address identifies the caller.
3. The saved frame pointer says where to look for the *next* caller.
4. Repeat.

This is fast and simple, but it works only when frame pointers are present.

### Strategy 2: DWARF unwinding

Without frame pointers, the unwinder needs a description of the stack for each
instruction. Compilers write one, called **DWARF unwind information** after
the debugging format that it comes from, into the binary. It has its own section, a
named part of the file, called **`.eh_frame`** (Exception Handling Frame).

!!! info "Why `.eh_frame` exists"
    `.eh_frame` was designed for C++ exceptions: when an exception is thrown,
    the runtime must unwind the stack to find the right `catch` block. Profilers
    and debuggers need the same data. On Linux, toolchains generate the section
    by default, so essentially every binary has one, even C code that never
    throws.

`.eh_frame` is a sequence of **Frame Description Entries** (FDEs). Each FDE covers
a contiguous range of instruction addresses, usually one function, and gives the
**unwind rules** for it:

- The caller's stack pointer, called the **Canonical Frame Address** (CFA).
  Typical rules define it as `RSP + N` or `RBP + 16`.

- The location of the return address, usually at a fixed offset from the CFA.
  On AArch64 it can still be in LR.

- The locations of the caller's saved registers, also relative to the CFA. For
  example, a function that uses RBX first saves the previous value on its stack.

The rules can change from one instruction to the next, because the prologue moves
the stack pointer and saves registers step by step:

<figure class="chr-fig chr-moves">
<svg viewBox="0 24 420 228" role="img" aria-labelledby="cfa-rules-title cfa-rules-desc">
  <title id="cfa-rules-title">The rule changes with each instruction</title>
  <desc id="cfa-rules-desc">A function starts with push rbx, sub rsp 16 and call f. At the first instruction the CFA is at RSP + 8. After the push it is at RSP + 16, and after the subtraction at RSP + 32. RSP moves up as the stack grows, and the CFA and the return address below it stay where they are.</desc>
  <text class="t-title t-start" x="14" y="42">INSTRUCTION</text>
  <text class="t-title t-start" x="124" y="42">CFA</text>
  <rect class="fig-panel" x="4" y="56" width="192" height="36"/>
  <text class="t-mono t-start" x="14" y="78.5">push rbx</text>
  <text class="t-mono t-start" x="124" y="78.5">RSP + 8</text>
  <rect class="fig-panel" x="4" y="100" width="192" height="36"/>
  <text class="t-mono t-start" x="14" y="122.5">sub rsp, 16</text>
  <text class="t-mono t-start" x="124" y="122.5">RSP + 16</text>
  <rect class="fig-panel" x="4" y="144" width="192" height="36"/>
  <text class="t-mono t-start" x="14" y="166.5">call f</text>
  <text class="t-mono t-start" x="124" y="166.5">RSP + 32</text>
  <path class="fig-box fig-box--muted" d="M232 217 V248 H340 V217"/>
  <text class="t-sm" x="286" y="237">caller's frame</text>
  <rect class="fig-box fig-box--accent" x="232" y="176" width="108" height="40"/>
  <text x="286" y="200.5">return address</text>
  <g class="fig-in-2">
    <rect class="fig-panel" x="232" y="136" width="108" height="40"/>
    <text x="286" y="160.5">saved RBX</text>
  </g>
  <g class="fig-in-4">
    <rect class="fig-panel" x="232" y="56" width="108" height="80"/>
    <text x="286" y="100.5">locals</text>
  </g>
  <text class="t-mono t-start" x="376" y="220.5">CFA</text>
  <g class="fig-out-2">
    <rect class="fig-ring" x="4" y="56" width="192" height="36"/>
    <path class="fig-line" d="M366 176 H341.5" marker-end="url(#arrow)"/>
    <text class="t-mono t-start" x="376" y="180.5">RSP</text>
    <path class="fig-line fig-line--accent" d="M366 176 V216 H341.5" marker-end="url(#arrow-accent)"/>
    <text class="t-mono t-accent t-start" x="376" y="200.5">+ 8</text>
  </g>
  <g class="fig-in-2"><g class="fig-out-4">
      <rect class="fig-ring" x="4" y="100" width="192" height="36"/>
      <path class="fig-line" d="M366 136 H341.5" marker-end="url(#arrow)"/>
      <text class="t-mono t-start" x="376" y="140.5">RSP</text>
      <path class="fig-line fig-line--accent" d="M366 136 V216 H341.5" marker-end="url(#arrow-accent)"/>
      <text class="t-mono t-accent t-start" x="376" y="180.5">+ 16</text>
  </g></g>
  <g class="fig-in-4">
    <rect class="fig-ring" x="4" y="144" width="192" height="36"/>
    <path class="fig-line" d="M366 56 H341.5" marker-end="url(#arrow)"/>
    <text class="t-mono t-start" x="376" y="60.5">RSP</text>
    <path class="fig-line fig-line--accent" d="M366 56 V216 H341.5" marker-end="url(#arrow-accent)"/>
    <text class="t-mono t-accent t-start" x="376" y="140.5">+ 32</text>
  </g>
</svg>
<figcaption>The framed instruction is the next to run. Each one that has run moves RSP away from the return address.</figcaption>
</figure>

To stay small, the rules are stored as a compact bytecode. Its instructions advance through
the function's
addresses and update one rule at a time, for example "from here on, RBX is saved
at CFA - 16". The unwinder runs them up to the sampled address, which leaves one
rule for the CFA and one for each saved register. A few rules are DWARF
expressions, small programs for a stack machine, for cases that a fixed offset
cannot describe.

One step of the unwinding loop works like this:

1. Look up the current instruction pointer (RIP/PC) in `.eh_frame` to find the
   FDE that covers this address. A second section, `.eh_frame_hdr`, holds a sorted
   index that makes this a binary search. If a binary has no such index, Chronon
   scans `.eh_frame` once and builds its own.
2. Apply the FDE's rules to the current registers and stack memory. This gives
   the CFA, the return address, and any saved caller registers.
3. Move to the caller: the instruction pointer becomes the return address, the
   stack pointer becomes the CFA, and the saved registers are restored.
4. Repeat until a frame has no return address (typically `_start` or a thread
   entry point).

If no FDE covers the current instruction pointer, the unwinder tries the frame
pointer for that step.

!!! info "macOS: Compact Unwind (`__unwind_info`)"
    The *primary* unwind format on macOS is Apple's **`__unwind_info`**, stored in
    the `__TEXT` segment. Most system libraries and user-compiled binaries use it
    instead of (or alongside) `.eh_frame`. It encodes the common patterns as one
    32-bit integer per function, which is much faster to look up and decode than
    DWARF's variable-length bytecode.

    Chronon tries `__unwind_info` first. An entry can say that its function needs
    DWARF, and Chronon then uses `__eh_frame`. This happens in special cases, such
    as assembly code or unusual prologues.

**DWARF vs frame pointers in practice.** A frame pointer is valid only between
the prologue and the epilogue, so a sample taken before or after can give an
incorrect stack. DWARF handles nearly all frames, because `.eh_frame` (or
`__unwind_info` on macOS) is almost always present. Frame pointers remain useful for
the rare code that was compiled without unwind information, by very old toolchains or
from hand-written assembly.

The **framehop** crate performs these steps. Where they run depends on the
platform:

- On Linux, Chronon copies registers and stack, resumes the thread, and unwinds
  from the copy. The pause covers the copy but not the frame walk.
- On macOS, the unwinder can need bytes outside the copied region and reads them
  from the target. The frame walk must therefore finish before the thread
  resumes, which makes the pause longer for deep stacks.

On both platforms, Chronon resolves symbols after the thread has resumed.

#### When the walk stops early

Chronon unwinds at most 1,024 native frames per thread. `--native-max-frames`
changes the limit. A walk can also end early because the unwind information is
wrong or because the stack copy is too small. What happens next depends on the
mode:

- `--native-only` keeps the frames that it recovered and adds `<stack truncated>`
  where the missing callers would be. Live dumps and binary replay preserve this
  marker even when statistics collection is disabled.
- `--native` rejects the sample if the stack copy was too small. In the other
  cases it keeps what it recovered and marks the gap with `<truncated tail>`.
  [Hybrid Merging](hybrid-merging.md#truncation-and-failed-merges) has the details.

`--show-stats` counts the two common causes separately, as `Frame limit reached`
and `Stack copy too small`. For the second one, increase `--native-stack-size`
and compare the result.

Native-only capture skips Linux kernel workers, which have no user stack. It
counts threads that it could not capture separately from threads whose captured
stack could not be unwound.

### Linux JIT code

A JIT compiler writes machine code into anonymous memory, so there is no file on
disk with symbols or `.eh_frame` rules for it. Without help, a profiler has no
name for such a frame and can only guess its caller from the frame pointer.

Some runtimes publish this information for debuggers through the
[GDB JIT interface](https://sourceware.org/gdb/current/onlinedocs/gdb.html/JIT-Interface.html):
a list in process memory of small ELF images (ELF is the format of Linux
executables and libraries), one for each piece of generated code. On 64-bit
Linux, Chronon reads that list and takes function names, code ranges, and
relocated `.eh_frame` rules from it. This works in every native mode, in dumps,
and with `--perf`. Names are
[demangled](modules-and-symbols.md#symbol-names-and-mangling). Source locations
are not read.

The runtime must register its code. For Numba and other LLVM JITs, see
[How to profile JIT-compiled code](../guide/how-to.md#how-to-profile-jit-compiled-code).

**Code that changes.** Chronon polls the list at most every 100 ms, or sooner
when the target's memory mappings change. If the unwind rules of a generated
frame fail, it also reloads that registration, at most once per second, and
retries the unwind. A captured sample keeps the symbols that were valid when it
was taken, even if the runtime later frees the code or reuses its addresses.

Polling can miss code that is registered only briefly, or addresses that are
reused quickly. If the unwind data of a function cannot be read, its name can
still appear without a complete stack.

**Core files.** `chronon dump --core` with `--native` or `--native-only` reads the
saved list once, before it unwinds any thread. The core must contain the list, the
ELF images, and the unwind data, possibly spread over adjacent segments. Chronon
does not replace missing bytes with the contents of a library on disk, but it
does need the original executable and shared libraries to find the list.

**Large frames.** With `--perf`, the stack copy is limited to 65,528 bytes, so a
generated frame larger than that loses its caller. Use `--native` or
`--native-only` with a sufficient `--native-stack-size` for such frames.

---

## Thread Suspension and `--blocking`

`--native` always suspends each thread while Chronon captures it, as described in
[Why we must stop the target](#why-we-must-stop-the-target). Chronon reads the
Python frames during the same stop, so adding `--blocking` changes little. That
flag is mainly for Python-only sampling, which does not stop the target by
default. [Blocking vs Non-blocking](blocking-mode.md) compares the modes and
their costs.

### Native-only threads

Not every thread in a Python process is a Python thread. C extensions, embedded
runtimes, and libraries like OpenBLAS or gRPC create their own OS threads and
never register them with CPython. Such a thread has no `PyThreadState` and no
Python frames, so `--native` alone leaves it out.

Add `--native-all-threads` to include these **native-only threads**. Each one
appears with a purely native stack, which shows the work of thread pools and
other native code inside the process.

---

## Native-only mode

`--native-only` treats the target as a native executable, even if it also runs
Python. Chronon captures registers and stack memory as before, then unwinds and
resolves the native frames. It skips everything that concerns Python: runtime
discovery, debug offsets, frame reads, and merging.

This is useful for:

- **Non-Python programs.** Profile C++, Rust, Go, or other native executables on
  Linux or macOS.

- **Interpreter overhead analysis.** CPython's eval loop, garbage collector,
  allocator, and dictionary lookups appear as ordinary native functions, because
  no Python frames replace them. The eval loop is
  `PyEval_EvalFrameDefault`, or a set of `TAIL_CALL_*` handlers in CPython builds
  with the tail-calling interpreter.

- **Lower per-sample cost.** Each sample needs less work, which can increase the
  sample rate that Chronon achieves.

---

## Summary

For each sampled thread, native profiling goes through these steps:

<figure class="chr-fig">
<svg viewBox="0 0 420 186" role="img" aria-labelledby="sample-steps-title sample-steps-desc">
  <title id="sample-steps-title">The steps of one native sample</title>
  <desc id="sample-steps-desc">On both platforms Chronon copies, unwinds, merges the Python frames and resolves the names. On Linux the thread is stopped only for the copy, on macOS for the copy and the unwind.</desc>
  <rect class="fig-fill" x="60" y="4" width="92" height="82"/>
  <text class="t-sm t-start" x="70" y="24">stopped</text>
  <text class="t-start" x="4" y="59.5">Linux</text>
  <rect class="fig-box" x="66" y="34" width="80" height="42" rx="6"/>
  <text x="106" y="59.5">copy</text>
  <rect class="fig-box" x="156" y="34" width="80" height="42" rx="6"/>
  <text x="196" y="59.5">unwind</text>
  <rect class="fig-box" x="246" y="34" width="80" height="42" rx="6"/>
  <text x="286" y="59.5">merge</text>
  <rect class="fig-box" x="336" y="34" width="80" height="42" rx="6"/>
  <text x="376" y="59.5">names</text>
  <rect class="fig-fill" x="60" y="100" width="182" height="82"/>
  <text class="t-sm t-start" x="70" y="120">stopped</text>
  <text class="t-start" x="4" y="155.5">macOS</text>
  <rect class="fig-box" x="66" y="130" width="80" height="42" rx="6"/>
  <text x="106" y="155.5">copy</text>
  <rect class="fig-box" x="156" y="130" width="80" height="42" rx="6"/>
  <text x="196" y="155.5">unwind</text>
  <rect class="fig-box" x="246" y="130" width="80" height="42" rx="6"/>
  <text x="286" y="155.5">merge</text>
  <rect class="fig-box" x="336" y="130" width="80" height="42" rx="6"/>
  <text x="376" y="155.5">names</text>
</svg>
<figcaption>The thread is stopped in the shaded part. On macOS, that includes the unwind.</figcaption>
</figure>

### Platform comparison

| Capability | Linux | macOS |
|------------|-------|-------|
| Process control | ptrace (`SEIZE` + `INTERRUPT`) | Mach task/thread ports |
| Register reading | `PTRACE_GETREGS` (x86-64), `PTRACE_GETREGSET` (AArch64) | `thread_get_state()` |
| Stack memory reading | `process_vm_readv(2)` | `mach_vm_remap()` |
| Initial thread discovery | `/proc/<pid>/task/` directory | `task_threads()` |
| New thread detection | Bounded `/proc/<pid>/task/` polling | Polling `task_threads()` |
| [Library change detection](modules-and-symbols.md#detecting-newly-loaded-libraries) | `r_debug` / `link_map` chain plus periodic maps reconciliation | `dyld_all_image_infos` polling |
| [Symbol resolution](modules-and-symbols.md#symbolization-backends) | GSYM files, then wholesym with local debug files and debuginfod, then the ELF symbol table | wholesym, or the dyld shared cache for system libraries |
| Thread suspension model | Per-thread `PTRACE_INTERRUPT` | Per-thread `thread_suspend()` |

## See also

- [Modules and Symbols](modules-and-symbols.md): the next step, which turns the addresses into names
- [Hybrid Merging](hybrid-merging.md): how the native frames join the Python frames
- [How to capture hybrid Python + native stacks](../guide/how-to.md#how-to-capture-hybrid-python-native-stacks)
