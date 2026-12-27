---
description: "How Chronon waits for a process to become Python, finds the runtime in its memory, and detects when it exits."
---

# Process Lifecycle

When you run `chronon run -- ./script.py`, the profiler cannot start sampling at
once. The command might invoke `/usr/bin/env`, which execs into `python3`, which
might be a symlink to `python3.13`. An `exec` replaces the program in a process,
together with its entire memory. The profiler has to work out *when* the child
becomes Python, *where* Python's runtime data structures live in memory, and,
once sampling is running, *when* the target dies.

This page answers those three questions in order. It follows the target from
spawn, through Python runtime discovery, to the exit detection that ends the
profiling session. When the target is already running (`chronon run --pid`),
there is no spawn, and the profiler begins with the startup probe loop. Sampling
also ends at the `--duration` limit, at Ctrl+C, and, except with `--native-only`,
when the target runs an `exec`.

<figure class="chr-fig">
<svg viewBox="0 0 420 284" role="img" aria-labelledby="run-lifecycle-title run-lifecycle-desc">
  <title id="run-lifecycle-title">The life of a profiling run</title>
  <desc id="run-lifecycle-desc">Chronon starts the command and looks for Python in it, again and again until it is found. Then it takes samples, again and again while the program runs. When the program exits, Chronon writes the profile.</desc>
  <rect class="fig-box" x="70" y="6" width="200" height="44" rx="6"/>
  <text x="170" y="33">start the command</text>
  <path class="fig-line" d="M170 50 V80.5" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="70" y="82" width="200" height="44" rx="6"/>
  <text x="170" y="109">look for Python</text>
  <path class="fig-line" d="M170 126 V156.5" marker-end="url(#arrow)"/>
  <rect class="fig-box fig-box--accent" x="70" y="158" width="200" height="44" rx="6"/>
  <text x="170" y="185">take a sample</text>
  <path class="fig-line" d="M170 202 V232.5" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="70" y="234" width="200" height="44" rx="6"/>
  <text x="170" y="261">write the profile</text>
  <path class="fig-line" d="M270 116 H286 a8 8 0 0 0 8 -8 V100 a8 8 0 0 0 -8 -8 H271.5" marker-end="url(#arrow)"/>
  <text class="t-start" x="306" y="108.5">not yet</text>
  <path class="fig-line" d="M270 192 H286 a8 8 0 0 0 8 -8 V176 a8 8 0 0 0 -8 -8 H271.5" marker-end="url(#arrow)"/>
  <text class="t-start" x="306" y="184.5">still running</text>
  <text class="t-start" x="182" y="146.5">found</text>
  <text class="t-start" x="182" y="222.5">exited</text>
</svg>
<figcaption>Chronon asks until it finds Python, then samples until the program ends.</figcaption>
</figure>

---

## Startup polling

Chronon spawns the command and then keeps asking the same question until it
gets an answer: is this Python yet? It does not attach with ptrace, the Linux
debugging interface, and nothing is watching for `exec`.

That sounds cruder than waiting for `exec`, but it handles more cases. A
wrapper might `exec` its way through three binaries before landing on the
interpreter. It might also never `exec` at all, and instead load an embedded
interpreter into the image it already has. Waiting for an `exec` notification
handles the first shape and misses the second entirely. Asking the current
image what it contains handles both, because the question does not care how
that image got there.

Everything that does not depend on the target, such as the configuration of the
**unwinder** (the part of Chronon that reads call stacks), is built before the
spawn. That keeps the gap between the child starting and Chronon attaching as
small as it can be, but it does not close it. The child runs free for the whole
of discovery. A script that does its interesting work in the first few
milliseconds can be finished before the first sample lands.

`--native-only` skips Python discovery: it
gives a spawned command 50 ms to start and then attaches through the native path.

## The startup probe loop

Each attempt looks for [`_PyRuntime`](#finding-pyruntime), checks its
[debug offsets](#reading-the-debug-offsets), and follows them to
[an interpreter](#locating-the-interpreter); the later sections explain these
steps. If an attempt fails, Chronon sleeps for 1 ms and tries again, until the
process exits or the startup deadline expires. Once discovery succeeds, Chronon
initializes the unwinder and starts sampling. A CPython version that Chronon does
not support ends the loop at once.

The same loop runs for `--pid`, because that process may have started a moment
ago and not have an interpreter yet.

When Chronon spawned the command and its executable is not Python, the loop also
checks direct children at most once every 10 ms, so a shell script that starts
Python can be profiled directly:

```console
$ chronon run -d 1 -- ./one.sh
● Running: ./one.sh
● Attaching to process 2225357...
● Following Python child 2225361 from wrapper 2225357...
● Profiling (Ctrl-C to stop)...
```

Chronon tries a single Python child immediately, without waiting for possible
future siblings. If it finds several at once, it stops with an error, because
one run profiles one process and Chronon cannot pick for you. A child that
disappears during discovery is skipped as long as the wrapper is still alive.

### Timeouts

`--startup-timeout` defaults to 500 ms. One absolute deadline bounds the loop,
for spawned commands and for `--pid`; an `exec` does not restart it. If a
program loads Python late, raise it.

### Failure behavior

If Python never becomes discoverable, Chronon reports the startup failure and
kills the command it spawned. A process given with `--pid` keeps running.
`--native` still requires Python; use `--native-only` for processes without a
Python runtime.

---

## Reading another process's memory

Every process has its own **virtual address space**. When Python pushes a stack
frame, the frame lives at an address that means something only inside that
process, and another process cannot follow the same pointer. The operating
system provides a way across for debuggers and profilers: Chronon asks the
kernel for "64 bytes at address `0x7f3a00012000` in process 1234", and the
kernel copies them into Chronon's own memory. The target keeps running while
this happens.

<figure class="chr-fig">
<svg viewBox="0 0 420 214" role="img" aria-labelledby="memory-copy-title memory-copy-desc">
  <title id="memory-copy-title">One address, two processes</title>
  <desc id="memory-copy-desc">The address 0x7f3a00012000 holds the frame of parse in the target and other data in Chronon. The kernel copies the frame from the target into a buffer in Chronon.</desc>
  <text class="t-start" x="8" y="18">Target</text>
  <rect class="fig-panel" x="8" y="28" width="142" height="180" rx="6"/>
  <text class="t-mono" x="79" y="50">0x7f3a00012000</text>
  <rect class="fig-box fig-box--accent" x="8" y="60" width="142" height="36"/>
  <text x="79" y="82.5">parse() frame</text>
  <text class="t-start" x="270" y="18">Chronon</text>
  <rect class="fig-panel" x="270" y="28" width="142" height="180" rx="6"/>
  <text class="t-mono" x="341" y="50">0x7f3a00012000</text>
  <rect class="fig-box" x="270" y="60" width="142" height="36"/>
  <text x="341" y="82.5">other data</text>
  <rect class="fig-box fig-box--accent" x="270" y="150" width="142" height="36"/>
  <text x="341" y="172.5">parse() frame</text>
  <path class="fig-line fig-line--accent fig-line--strong" d="M151 78 H180 a8 8 0 0 1 8 8 V160 a8 8 0 0 0 8 8 H269" marker-end="url(#arrow-bold)"/>
  <text class="t-start" x="200" y="119">kernel</text>
  <text class="t-start" x="200" y="136">copies</text>
</svg>
<figcaption>The same address holds something else in each process, so Chronon asks the kernel for a copy.</figcaption>
</figure>

On Linux, the primary mechanism is the `process_vm_readv(2)` syscall, a
single kernel call that copies a region of memory from the target into a
local buffer. This is the fastest option: it uses a dedicated
cross-process copy path, with no context switch into the target and no
signals sent.

If this syscall is unavailable (`ENOSYS`, typically older kernels), Chronon
falls back to reading from `/proc/<pid>/mem`, a file through which the kernel
exposes the target's address space. This returns the same bytes but is slower.
The fallback is automatic, and once triggered it stays in place for the rest of
the session. Set `CHRONON_MEMORY_READER=proc-mem` to select `/proc/<pid>/mem`
explicitly.

On macOS, the equivalent is `mach_vm_read_overwrite()`, a Mach kernel call
that reads from another task's address space ("task" is Mach's name for a
process). Mach, the core of the macOS kernel, controls access through **task
ports**, which are handles that grant control over a process. Chronon
obtains the target's task port via `task_for_pid()` and uses it for all
subsequent memory reads.

!!! warning "Permissions"
    **Linux:** The kernel lets a process read the memory of another process
    that belongs to the same user. The Yama security module can restrict this
    further with `/proc/sys/kernel/yama/ptrace_scope`:

    | Value | Who can read the target |
    |-------|-------------------------|
    | 0 | Any process of the same user |
    | 1 | An ancestor of the target, or a process with `CAP_SYS_PTRACE`. `chronon run -- command` works; `--pid` usually needs the capability |
    | 2 | Only a process with `CAP_SYS_PTRACE` |
    | 3 | Nobody, not even root |

    To attach to processes of other users, or from a container that restricts
    ptrace, grant `CAP_SYS_PTRACE` (e.g., `--cap-add=SYS_PTRACE` in Docker).

    **macOS:** The caller needs root or an appropriate debugger
    entitlement (for example, `com.apple.security.cs.debugger`).

Reading without stopping has a cost: the target can change a structure between
two reads, which produces a **torn stack**. Chronon accepts that by default,
because a few failed samples matter less to a statistical profile than a pause
in the target for every sample.
[Blocking vs Non-blocking](blocking-mode.md) shows how often it happens and
how `--blocking` avoids it.

---

## Finding PyRuntime

Now that Chronon can read the target's memory, it needs to know *where*
to read. The profiler's goal is to find CPython's call stacks, but call
stacks are deeply nested inside CPython's runtime state. The entry point
to all of it is a single struct called **`_PyRuntime`**.

`_PyRuntime` is CPython's master control block. It holds pointers to every
interpreter instance, which in turn hold pointers to every thread, which
hold pointers to every frame on the call stack. If the profiler can find
`_PyRuntime`, it can reach everything else by following pointers.

### Sections and ASLR

Executables on Linux (ELF format) and macOS (Mach-O format) are divided
into named **sections**, which are regions of data with specific purposes.
For example, `.text` holds executable machine code, `.data` holds
initialized global variables, and `.rodata` holds read-only constants.
These sections are defined when the program is compiled and linked, and
the operating system's loader maps them into memory when the program
starts.

CPython takes advantage of this by defining its own custom section named
**`.PyRuntime`** that contains the runtime state struct. This means the
profiler does not need to search through all of the target's memory. It
only has to find this section.

!!! info "The section name"
    The ELF section is `.PyRuntime` (with a leading dot, following ELF
    naming convention). Chronon strips the dot when searching, so both
    `.PyRuntime` and `PyRuntime` are matched.

The complication is **ASLR** (Address Space Layout Randomization). As a security
measure, the OS loads shared libraries and position-independent executables at a
random base address every time they start. This means that while the
`.PyRuntime` section's position *within the file* is fixed when Python is built,
its actual address *in memory* changes on every run. The profiler cannot just
look up the section offset in the ELF or Mach-O headers and use that directly.
It must combine the on-disk offset with the binary's actual load address in the
running process to compute where `PyRuntime` ended up this time. Many Linux
builds of Python are executables that are not position-independent. They always
load at the same address, and the same calculation works for them.

<figure class="chr-fig">
<svg viewBox="0 0 420 268" role="img" aria-labelledby="pyruntime-title pyruntime-desc">
  <title id="pyruntime-title">PyRuntime in two runs of the same Python</title>
  <desc id="pyruntime-desc">In run 1, libpython starts at 0x702955a00000 and PyRuntime is at 0x702956d98648. In run 2, they are at 0x7adde0e00000 and 0x7adde2198648. The distance between the two is 0x1398648 in both runs.</desc>
  <text x="159" y="18">run 1</text>
  <rect class="fig-panel" x="112" y="28" width="94" height="236" rx="6"/>
  <rect class="fig-box" x="112" y="44" width="94" height="124"/>
  <text class="t-mono t-start" x="0" y="48">0x702955a00000</text>
  <path class="fig-line fig-line--accent" d="M124 46 V126" marker-start="url(#arrow-accent)" marker-end="url(#arrow-accent)"/>
  <text class="t-mono t-accent t-start" x="131" y="90">0x1398648</text>
  <path class="fig-line fig-line--accent fig-line--strong" d="M112 128 H206"/>
  <text class="t-mono t-accent t-start" x="0" y="132">0x702956d98648</text>
  <text class="t-mono t-accent t-start" x="0" y="149">.PyRuntime</text>
  <text x="159" y="153">libpython</text>
  <text x="371" y="18">run 2</text>
  <rect class="fig-panel" x="324" y="28" width="94" height="236" rx="6"/>
  <rect class="fig-box" x="324" y="126" width="94" height="124"/>
  <text class="t-mono t-start" x="209" y="130">0x7adde0e00000</text>
  <path class="fig-line fig-line--accent" d="M336 128 V208" marker-start="url(#arrow-accent)" marker-end="url(#arrow-accent)"/>
  <text class="t-mono t-accent t-start" x="343" y="172">0x1398648</text>
  <path class="fig-line fig-line--accent fig-line--strong" d="M324 210 H418"/>
  <text class="t-mono t-accent t-start" x="209" y="214">0x7adde2198648</text>
  <text class="t-mono t-accent t-start" x="209" y="231">.PyRuntime</text>
  <text x="371" y="235">libpython</text>
</svg>
<figcaption><code>libpython</code> loads at a new address in each run. <code>.PyRuntime</code> is always the same distance into it.</figcaption>
</figure>

!!! info "Static vs dynamic linking"
    Python can be built as a single statically-linked executable, or as a
    thin launcher that links against a shared library (such as `libpython3.14.so` on
    Linux, `Python.framework` on macOS). In the static case, `.PyRuntime`
    is in the main executable. In the dynamic case, it is in the shared
    library. Chronon handles both by searching every binary that the target
    has loaded. A program that embeds Python under any other name works too.

### On Linux

The search works by cross-referencing two sources of information: the
target's memory map (which shows what is loaded and where) and the on-disk
binary files (which describe the internal layout of each loaded library).

1. **Read the memory map.** The kernel exposes `/proc/<pid>/maps`, a text
   file that lists every memory mapping in the target process: the address
   range, permissions, and the path of the backing file. Each line looks
   like:

    ```
    7f3a0e200000-7f3a0e400000 r-xp 00000000 08:01 1234  /usr/lib/libpython3.14.so
    ```

    This tells the profiler which files are loaded and at what addresses.

2. **Search the mapped files.** Skip mappings with no backing file, such as
   `[heap]`, `[stack]`, and `[vdso]`. Put files whose names start with
   `python`, `Python`, or `libpython` first, because they are the likely
   matches. For each file, open the ELF binary and search its section headers
   for `.PyRuntime`.

3. **Compute the runtime address.** When the section is found, compute
   the ASLR-adjusted address. The ELF file gives the section's address and the
   address of the first part of the file that gets loaded (its first `PT_LOAD`
   segment). The distance between the two, added to the start of the mapping, is
   the actual address of `_PyRuntime` in the target's memory right now.

4. **Check for a live runtime.** Read the
   [debug offsets](#reading-the-debug-offsets) at that address and require a
   non-NULL interpreter pointer. A process can map a second copy of `libpython`
   that it never initialized; that copy fails the check and the search
   continues. The first live runtime wins.

If the file on disk was deleted or replaced, for example by a package upgrade
while the program runs, its section headers cannot be read. Chronon then scans
the binary's writable mappings in memory for the magic cookie that starts the
debug offsets.

### On macOS

The macOS search follows the same logic but uses different OS APIs, since
macOS does not expose `/proc` like Linux does.

1. **Obtain a task port.** Get a Mach task port for the target process via
   `task_for_pid()`. This handle is needed for all subsequent Mach kernel
   calls.

2. **List the loaded images.** Read the list that the dynamic linker, `dyld`,
   keeps in the target's memory. `task_info(TASK_DYLD_INFO)` says where it is.

3. **Search for the section.** Read each image's Mach-O header from
   the target's memory and search it for a `PyRuntime` section. No file on disk
   is opened.

4. **Compute the runtime address and check it.** Adjust the section's address by
   the image's load address, then require valid debug offsets and
   an interpreter, just as on Linux.

If the `dyld` list yields no runtime, Chronon walks the target's memory with
`mach_vm_region()` and searches every readable and executable region that
has a backing file.

---

## Reading the debug offsets

At the start of `PyRuntime`, CPython places a table for external tools: the
**debug offsets**.

CPython's internal structs (`PyInterpreterState`, `PyThreadState`,
`_PyInterpreterFrame`, `PyCodeObject`) change layout between versions.
Fields move, new fields are added, struct sizes grow. A profiler that
hardcoded these layouts would break on every CPython release, requiring
constant updates to match each new version.

The debug offsets solve this problem. They are a table that tells external tools
where every field is within each internal struct. Instead of the profiler
needing to know that the `native_thread_id` field is at byte offset 160 in
Python 3.14 but at byte offset 184 in Python 3.15, CPython itself publishes
these offsets at runtime. The profiler reads this table once during attach and
uses it for all subsequent memory reads.

<figure class="chr-fig">
<svg viewBox="0 0 340 304" role="img" aria-labelledby="debug-offsets-title debug-offsets-desc">
  <title id="debug-offsets-title">The same field in two Python versions</title>
  <desc id="debug-offsets-desc">Each Python holds its debug offsets and its thread states. In Python 3.14 the debug offsets say that native_thread_id is at byte 160 of the thread state. In Python 3.15 they say 184, and the field is farther right.</desc>
  <rect class="fig-panel" x="4" y="4" width="332" height="142" rx="7"/>
  <text class="t-start" x="16" y="26">Python 3.14</text>
  <text class="t-sm t-start" x="16" y="46">debug offsets</text>
  <rect class="fig-box" x="16" y="52" width="212" height="26" rx="5"/>
  <text class="t-mono t-start" x="26" y="69">native_thread_id</text>
  <text class="t-mono t-accent t-end" x="218" y="69">160</text>
  <text class="t-sm t-start" x="16" y="102">thread state</text>
  <path class="fig-line fig-line--faint" d="M324 108 H16 v26 H324 M28 108 v26 M40 108 v26 M52 108 v26 M64 108 v26 M76 108 v26 M88 108 v26 M100 108 v26 M112 108 v26 M124 108 v26 M136 108 v26 M148 108 v26 M160 108 v26 M172 108 v26 M184 108 v26 M196 108 v26 M208 108 v26 M220 108 v26 M232 108 v26 M244 108 v26 M256 108 v26 M268 108 v26 M280 108 v26 M292 108 v26 M304 108 v26 M316 108 v26"/>
  <rect class="fig-dot" x="256" y="108" width="12" height="26"/>
  <path class="fig-line fig-line--accent" d="M229 65 H254 a8 8 0 0 1 8 8 V106.5" marker-end="url(#arrow-accent)"/>
  <rect class="fig-panel" x="4" y="158" width="332" height="142" rx="7"/>
  <text class="t-start" x="16" y="180">Python 3.15</text>
  <text class="t-sm t-start" x="16" y="200">debug offsets</text>
  <rect class="fig-box" x="16" y="206" width="212" height="26" rx="5"/>
  <text class="t-mono t-start" x="26" y="223">native_thread_id</text>
  <text class="t-mono t-accent t-end" x="218" y="223">184</text>
  <text class="t-sm t-start" x="16" y="256">thread state</text>
  <path class="fig-line fig-line--faint" d="M324 262 H16 v26 H324 M28 262 v26 M40 262 v26 M52 262 v26 M64 262 v26 M76 262 v26 M88 262 v26 M100 262 v26 M112 262 v26 M124 262 v26 M136 262 v26 M148 262 v26 M160 262 v26 M172 262 v26 M184 262 v26 M196 262 v26 M208 262 v26 M220 262 v26 M232 262 v26 M244 262 v26 M256 262 v26 M268 262 v26 M280 262 v26 M292 262 v26 M304 262 v26 M316 262 v26"/>
  <rect class="fig-dot" x="292" y="262" width="12" height="26"/>
  <path class="fig-line fig-line--accent" d="M229 219 H290 a8 8 0 0 1 8 8 V260.5" marker-end="url(#arrow-accent)"/>
</svg>
<figcaption>The thread ID moved. Each Python carries its own table that says where it is.</figcaption>
</figure>

This is the same protocol described in CPython's
[remote debugging documentation](https://docs.python.org/3/howto/remote_debugging.html),
which was designed for tools like Chronon.

### Validation

Before trusting the data at the `PyRuntime` address, the profiler needs
to verify that it is looking at a supported Python process.

The debug offsets struct begins with an 8-byte magic cookie: the ASCII
string **`xdebugpy`**. The profiler reads these bytes first and checks
them. If they do not match, the target is either not a Python process or is
too old to support external profiling (upstream CPython introduced the debug
offsets in Python 3.13).

After the cookie comes a packed version number that encodes the major,
minor, and micro version along with the release level (alpha, beta,
release candidate, or final). The profiler extracts the minor version to
determine which struct layout to use, since the debug offsets have grown
across Python releases as new fields were added.

!!! tip "Version-specific layouts"
    Each CPython version has a slightly different debug offsets struct, as
    new capabilities are added over time. Chronon parses the
    version-specific layout and converts it to an internal canonical
    format, so the rest of the profiler does not depend on the
    version.

    | Version | Notes |
    |---------|-------|
    | 3.12 | Patched fork only. Debug offsets at a fixed, non-zero offset from `PyRuntime`. Uses a 9-byte cookie field (first 8 checked) and backports the per-thread fields of 3.15 and code object generation counters. |
    | 3.13 | First upstream version. Debug offsets at offset 0. |
    | 3.14 | Adds generation counters for code objects and for the [thread-local bytecode caches](sampling-python.md#thread-local-bytecode-caches-tlbc) (TLBC), the main thread pointer, and set and generator layouts. |
    | 3.15 | Adds the base frame, the frame-cache bookmark, per-thread GIL flags, exception state, and the GC frame. |

    The profiler tries offset 0 first. If the cookie is not valid there,
    it falls back to the 3.12 location.

After parsing, Chronon validates that CPython's reported struct sizes
do not exceed its internal read buffers. This is a safety check that
catches mismatches between the profiler and an unexpected CPython build
before they cause out-of-bounds reads.

### What the table contains {#whats-in-the-table}

The debug offsets contain byte offsets for every internal CPython struct
the profiler needs to traverse. Here are the
groups most important for profiling.
[Sampling Python](sampling-python.md) shows how these fields are used.

**RuntimeState** describes how to navigate `_PyRuntimeState`, the
top-level struct:

- `interpreters_head`: pointer to the first interpreter
- `finalizing`: whether the runtime is shutting down

**InterpreterState** describes the fields of a `PyInterpreterState`,
which represents one Python interpreter instance:

- `threads_head`: head of the thread linked list
- `ceval_gil` / `gil_runtime_state`: GIL state (whether it is locked and
  which thread holds it)
- `gc`: garbage collection state (whether collection is in progress)

**ThreadState** describes the fields of a `PyThreadState`, which
represents one Python thread:

- `current_frame`: the newest frame on this thread's call stack
- `native_thread_id`: the OS-level thread ID
- `next`: linked list pointer for walking all threads
- `status`: execution state flags
- `holds_gil`, `gil_requested`, `current_exception`: GIL and exception
  state (3.15 and patched 3.12; Chronon uses the exception state only on 3.15)

**InterpreterFrame** describes the fields of `_PyInterpreterFrame`, which
represents one frame on the call stack (i.e., one active function call):

- `executable`: pointer to the `PyCodeObject` being executed
- `previous`: pointer to the caller's frame (the link Chronon follows
  to walk the stack)
- `instr_ptr`: the current bytecode instruction pointer (used for line
  number resolution)

**CodeObject** describes the metadata for a Python function
(`PyCodeObject`):

- `qualname`: the function's qualified name (a Python string object)
- `filename`: the source file path (a Python string object)
- `linetable`: compressed bytecode-to-source-location mapping
- `firstlineno`: the first line number of the function

**UnicodeObject** describes the layout of Python string objects
(`PyUnicodeObject`):

- `state`, `length`, `asciiobject_size`: needed to read function names
  and filenames from the target's memory

The debug offsets also include layouts for additional Python types (tuples,
dicts, lists, bytes, floats, ints, sets), which Chronon needs to show
[local variables](locals.md).

There is also a `free_threaded` flag that indicates whether the target is a
free-threaded Python build, which runs without the global interpreter lock
(GIL). On such a build Chronon decides differently whether a thread is active,
which copy of the bytecode it runs, and how a string header is laid out.
[Free-threaded Python](sampling-python.md#free-threaded-python) explains the
first two.

---

## Locating the interpreter

With the debug offsets parsed, the profiler knows the byte offset of every field
it needs. The first pointer it follows is `interpreters_head`, the starting
point for all interpreter data. The profiler reads the pointer value at:

```
PyRuntime_address + debug_offsets.runtime_state.interpreters_head
```

This yields the address of the first `PyInterpreterState`, a struct that
represents an isolated Python interpreter instance. Most Python programs
have exactly one interpreter, but the subinterpreters feature can create
more. By default Chronon samples only the main interpreter; with
`--subinterpreters` it follows the linked list and samples all of them.

From the interpreter state, the profiler can reach everything it needs for
sampling:

- **All threads** via `threads_head`, which points to the head of a
  linked list of `PyThreadState` structs. The profiler walks this list
  (following `next` pointers) to discover every Python thread. Each thread
  state contains the thread's current call stack, its OS-level thread ID,
  and status flags that indicate whether the thread is running, waiting,
  or holding the GIL.
- **GIL state** via the `ceval_gil` offset, to determine which thread
  holds the GIL, the lock that lets only one thread run Python code at a time.
  The GIL profiling mode depends on this.
- **GC state** via `gc`, to detect when the interpreter is inside a
  garbage collection cycle. Knowing this lets Chronon annotate samples
  that were taken during GC, so users can see how much time garbage
  collection consumes.

The attach phase is now complete, and sampling can begin.

!!! note "Core dump analysis"
    Attaching to a **live** process and analyzing a **core dump** follow
    the same conceptual path (find `PyRuntime`, read debug offsets,
    locate the interpreter) but use different mechanisms for memory reads.
    See [Core Dump Analysis](core-dumps.md) for the differences.

---

## Detecting process exit

Once the profiler enters the sampling loop, it needs to know promptly
when the target dies, both to stop wasting effort on a dead process
and to avoid mistaking exit-related errors (`ESRCH` from a vanished PID)
for transient sampling failures that should be retried.

The difficulty is that not every memory read error means the process is
gone. A transient `/proc` failure, a thread exiting while the process
continues, or a momentary permission change can all produce the same
error codes as genuine process death. Polling `/proc/<pid>` is fragile
too. A process that has exited stays in the process table as a **zombie**, and
keeps its `/proc` entry, until its parent collects the exit status. After that,
the kernel can give the same PID to a different process.

Chronon solves this with **authoritative OS-level exit watchers** that
ask the kernel directly: "has this specific process exited?"

**On Linux**, the mechanism is `pidfd_open(2)` (available since Linux
5.3), which returns a file descriptor referring to a specific process.
Unlike a PID, a pidfd is immune to PID recycling: it refers to the exact
process that was alive when the fd was created. The sampling loop polls this
fd with a zero-timeout `poll(2)` call, at most once every 5 ms. When
the process exits, the kernel makes the pidfd readable (`POLLIN` /
`POLLHUP`), and the poll returns immediately. While the process is alive,
the poll returns zero events. Once the watcher has seen the exit, it remembers it
and never issues another syscall.

**On macOS**, the equivalent mechanism is **kqueue** with `EVFILT_PROC`
and the `NOTE_EXIT` filter flag. The profiler creates a kqueue at session
start, registers the target PID for exit notifications, and polls with a
zero-timeout `kevent` call at the same rate. When `NOTE_EXIT` fires, the
process has exited. This watcher remembers the exit too.

!!! info "Graceful fallback"
    If the authoritative watcher cannot be created (older kernel,
    permission denied, process already gone), the profiler falls back to
    direct liveness checks. On Linux, it lists `/proc/<pid>/task`. If only the
    main thread is left, it checks the state character in
    `/proc/<pid>/task/<pid>/stat`: `Z` (zombie), `X` (dead), and `x` (dead,
    older kernels) mean that the process is gone.

    On macOS, it asks `proc_pidinfo()` for the process status, and uses
    `kill(pid, 0)` only if that gives no answer.

    These checks recognize zombies, but a recycled PID can fool them. If polling
    the authoritative watcher fails mid-session, it is discarded and the
    fallback takes over for the remainder of the run.

To confirm an exit, the profiler uses both mechanisms in a **two-tier
pattern**: it polls the authoritative watcher first, and if that reports no
exit, it runs the direct liveness check as well. The debug log says which of
the two detected the exit.

The sampling loop triggers exit confirmation in three situations:

- **After a sampling error.** When a sample attempt fails with an error
  that looks like process exit (`ESRCH`, `ENOENT`), the loop runs the
  two-tier check before stopping. This prevents a single transient error
  from ending the session prematurely.

- **After an empty thread iteration.** A live Python process always has
  at least one thread. An empty thread list is a strong signal that the
  process is gone, so the loop confirms it, at most once every 5 ms.

- **Periodically.** Even when sampling succeeds, the loop runs an exit
  probe every 100 ms. This catches cases where the process exits cleanly
  but its memory remains readable for a brief window. The periodic probe
  is rate-limited to avoid turning every sampling iteration into a
  syscall.

---

## Detecting exec transitions

Separate from exit detection, the profiler monitors whether the target
process **replaces its image** via `exec(2)` while sampling is running.
An exec replaces the entire address space: all cached pointers (the
`_PyRuntime` address, debug offsets, interpreter state) become invalid.
Continuing to sample after an exec would read garbage from the new
process image.

Exec-transition detection uses a **process image identity**: a snapshot
of the target's executable path and an exec marker that changes on each
exec. The profiler captures this identity at session start and
periodically re-reads it during sampling (every 100 ms, rate-limited).

**On Linux**, the preferred exec marker is the `AT_RANDOM` cookie: 16 bytes of
random data the kernel generates fresh on every exec. The auxiliary vector
(auxv), a list of values that the kernel hands to each new program, gives their
address in `/proc/<pid>/auxv`, and Chronon compares the first 8 bytes. If they
are unreadable, it falls back to the address of the executable's code mapping
from `/proc/<pid>/maps`, which changes only if the executable is
position-independent and ASLR moves it. The executable path comes from
`/proc/<pid>/exe`, with the ` (deleted)` suffix stripped to avoid spurious
changes during exec transitions.

**On macOS**, the exec marker is the address of the executable's code region,
found with `mach_vm_region()`. ASLR changes it on most execs.

When an exec is detected, `--native-only` mode reloads its module list and
continues (native-only profiling does not depend on Python-specific
addresses). All other modes stop sampling, because the cached
Python runtime addresses are now invalid. Chronon warns, writes the profile it
collected before the exec, and leaves the new program running:

```console
⚠ Target process 2227748 changed process image; writing the profile collected before
│ exec.
```

---

## Summary

### Platform comparison

| Capability | Linux | macOS |
|------------|-------|-------|
| Startup readiness | Runtime polling | Runtime polling |
| Memory reads | `process_vm_readv(2)` (fallback `/proc/<pid>/mem`) | `mach_vm_read_overwrite()` via task port |
| Loaded binaries | `/proc/<pid>/maps` | `dyld` image list (fallback `mach_vm_region()`) |
| Process exit watcher | `pidfd_open` + `poll` | kqueue `EVFILT_PROC` + `NOTE_EXIT` |
| Liveness fallback | `/proc/<pid>/task` and its `stat` files | `proc_pidinfo()` (fallback `kill(pid, 0)`) |
| Exec marker | `AT_RANDOM` auxv cookie (fallback code mapping address) | Address of the executable's code region |

### Ptrace across the lifecycle

On Linux, `--blocking`, `--native`, and `--native-only` use ptrace during sampling
to stop threads and read registers. Other runs never use it.

See [Blocking vs Non-blocking](blocking-mode.md) and
[Native Stack Unwinding](native-unwinding.md) for how sampling-time
ptrace works.

---

## See also

- [Sampling Python](sampling-python.md)
- [Blocking vs Non-blocking](blocking-mode.md)
- [Native Stack Unwinding](native-unwinding.md)
- [Subprocess Tracking](subprocess-tracking.md)
- [Core Dump Analysis](core-dumps.md)
