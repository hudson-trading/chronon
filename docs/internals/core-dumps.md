---
description: "How Chronon extracts Python and native stacks from a core file after a crash, and what a core dump cannot show."
---

# Core Dump Analysis

When a Python process crashes, the operating system can preserve a
snapshot of its memory in a file called a **core dump**. Chronon
can open this file and extract the same Python stack traces (and
optionally native C/C++/Rust frames) that it would collect from a
running process, long after the process has died.

This program crashes on purpose, by reading an invalid address from C code:

```python title="crash.py"
import ctypes, threading, time

def inner():
    ctypes.string_at(1)      # invalid address: SIGSEGV

def outer():
    inner()

threading.Thread(target=time.sleep, args=(60,), daemon=True).start()
time.sleep(0.3)
outer()
```

Its core file still holds the complete answer to "what was it doing?" (paths
shortened):

```console
$ chronon dump --core core.2339629 --native --no-source
...
    ◎ Thread 2339629 GIL
      Frame 0  _strlen_evex (strlen-evex-base.S:81:1) [libc.so.6 +0x1aac5c]
      Frame 1  string_at @ /usr/lib/python3.14/ctypes/__init__.py:624:12
      Frame 2  inner @ crash.py:4:5
      Frame 3  outer @ crash.py:7:5
      Frame 4  <module> @ crash.py:11:1
```

`strlen` in the C library crashed, and the Python frames below it show who
passed the bad address.

This page explains how Chronon gets from the file to that output: what a core
dump contains, how Chronon finds the libraries and the Python runtime
inside it, and where it gets the memory that the kernel left out. For the
commands, see
[How to analyze a core dump](../guide/how-to.md#how-to-analyze-a-core-dump).

!!! note "Scope"
    This page covers analyzing core dumps from **Linux** systems. Core
    dump analysis relies on ELF-specific structures and kernel notes that
    are not available on macOS or other platforms.

---

## What a core dump contains {#what-is-in-a-core-dump}

A core dump is an ELF file, the same format used for executables and
shared libraries on Linux. Where those contain code and data laid
out for the loader, a core dump contains a snapshot of a process's memory and
metadata about its threads.

<figure class="chr-fig">
<svg viewBox="0 0 420 232" role="img" aria-labelledby="core-file-title core-file-desc">
  <title id="core-file-title">What the kernel saves in a core file</title>
  <desc id="core-file-desc">The kernel copies the heap, the thread stacks and the global variables of the process into the core file. It leaves the code out.</desc>
  <rect class="fig-panel" x="4" y="4" width="172" height="224" rx="8"/>
  <text class="t-title t-start" x="16" y="27">PROCESS MEMORY</text>
  <rect class="fig-panel" x="244" y="4" width="172" height="224" rx="8"/>
  <text class="t-title t-start" x="256" y="27">CORE FILE</text>
  <rect class="fig-box" x="16" y="40" width="148" height="38" rx="5"/>
  <text x="90" y="64">heap</text>
  <rect class="fig-box fig-box--accent" x="256" y="40" width="148" height="38" rx="5"/>
  <text x="330" y="64">heap</text>
  <path class="fig-line" d="M164 59 H254.5" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="16" y="86" width="148" height="38" rx="5"/>
  <text x="90" y="110">stacks</text>
  <rect class="fig-box fig-box--accent" x="256" y="86" width="148" height="38" rx="5"/>
  <text x="330" y="110">stacks</text>
  <path class="fig-line" d="M164 105 H254.5" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="16" y="132" width="148" height="38" rx="5"/>
  <text x="90" y="156">globals</text>
  <rect class="fig-box fig-box--accent" x="256" y="132" width="148" height="38" rx="5"/>
  <text x="330" y="156">globals</text>
  <path class="fig-line" d="M164 151 H254.5" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="16" y="178" width="148" height="38" rx="5"/>
  <text x="90" y="202">code</text>
  <rect class="fig-box fig-box--muted" x="256" y="178" width="148" height="38" rx="5"/>
  <text x="330" y="202">left out</text>
</svg>
<figcaption>The kernel saves what only the process had. Code is left out, because it is still on disk.</figcaption>
</figure>

### Memory segments

The bulk of the core file is **memory segments** (ELF `PT_LOAD`
entries). Each one records a region of the process's virtual address
space: the virtual address where it was mapped, its size, and the
actual bytes that were there at the time of the dump.

When a process is running, its address space is divided into many
regions: the main executable's code and data, the heap, the stack for
each thread, memory-mapped files, shared libraries, and anonymous
mappings. The kernel walks these regions and describes each one in the
core file as a segment. Later, when a tool wants to read "address
`0x7f3a00012000`" from the dead process, it searches these segments to
find which one contains that address and reads the corresponding bytes
from the file.

Not all bytes make it into the core file. The kernel applies a filter
(controlled by `/proc/<pid>/coredump_filter`) that decides which memory
to include. By default, it includes anonymous memory (heap and stacks) and the
pages of private file mappings that the process has modified (mutable data). It
**omits most unmodified file-backed pages**, like the `.text` and `.rodata`
segments of shared libraries, because these pages are identical to what is on
disk in the original library files.
[Reading missing pages from disk](#reading-missing-pages-from-disk) explains
how Chronon fills these gaps.

### Metadata notes

In addition to memory, the kernel attaches structured metadata to the
core file as **ELF notes**. These are typed blobs of data that describe
the process's state at a level above raw memory. Three of them matter most to
Chronon:

**`NT_PRSTATUS`**: one per thread. Each contains the CPU register
state of that thread at the moment the core was written: the instruction
pointer (where the thread was executing), the stack pointer (where the
top of the stack was), the frame pointer (used for stack walking), and
other general-purpose registers. The thread's ID is also included.
Native unwinding depends on this note, because you cannot walk a call
stack without knowing where it starts.

**`NT_AUXV`**: the auxiliary vector. When the kernel launches a process, it
passes an array of key-value pairs to the dynamic linker with information about
the execution environment: page size, entry point, and the location of the
program header table, the list of the program's segments, in memory. Chronon
uses three entries from this vector (`AT_PHDR`, `AT_PHNUM`, `AT_PHENT`) to find
the program header table inside the core dump's memory, which is the first step
toward discovering shared libraries via the
[rendezvous structure](#method-1-the-rendezvous-structure).

**`NT_FILE`**: a kernel-generated list of every file-backed memory
mapping. Each entry records a virtual address range, a file offset, and
the path to the backing file. This is essentially the same information
as `/proc/<pid>/maps`, preserved in the core file for tools that need
it after the process is gone.

---

## Using it

```bash
# Python-only stacks from a core file
chronon dump --core /path/to/core

# Hybrid Python + native (C/C++/Rust) stacks
chronon dump --core /path/to/core --native

# Native stacks, including processes without Python
chronon dump --core /path/to/core --native-only
```

Both native modes read saved [GDB JIT registrations](native-unwinding.md#linux-jit-code)
for generated function names and unwind rules. The registered objects and their
runtime unwind data must be present in the core.

!!! warning "Library files must be present"
    The core file alone does not contain enough information for analysis.
    The original `python` executable and shared libraries (libpython, libc,
    extension modules) must still be present on disk at their original paths.
    Chronon needs to read ELF section headers from these files to locate
    `_PyRuntime`, and DWARF unwind tables to walk native stacks. If the core
    file came from a container or a different machine, the library files from
    that environment must be accessible at the same paths.

---

## Opening the core file

Core dumps from real Python applications can easily be several
gigabytes, too large to read entirely into memory. Chronon therefore
**memory-maps** the file: the operating system makes the file's contents
accessible as if they were in memory, but loads each page only when it
is accessed.

After mapping the file, Chronon validates the ELF header. The file must
be marked as `ET_CORE` (ELF type 4), which distinguishes it from
regular executables and shared libraries, and it must be a 64-bit file with
the byte order of the machine that runs Chronon. Any other file is rejected
with an error.

The final step is building an index of the memory segments. Chronon
extracts all the `PT_LOAD` entries from the ELF program headers and
sorts them by virtual address. This sorted list is the bridge between
the dead process's address space and the bytes in the core file: when
Chronon needs to read an address, it binary-searches this list to find
which segment contains it, then computes the file offset and reads the
bytes from the memory-mapped file.

At this point, Chronon can read any address that the kernel included in the
dump, but it does not yet know where Python's data structures are. To find them,
it first has to discover the loaded libraries.

---

## Discovering shared libraries

When profiling a live process, Chronon reads `/proc/<pid>/maps` to find
out which libraries are loaded and where. A dead process has no `/proc` entry,
so Chronon must recover the same information from the core dump itself.

There are two independent ways to do this, and Chronon supports both. One
follows the dynamic linker's own records, and the other reads a list written by
the kernel. [Modules and Symbols](modules-and-symbols.md) describes what happens
to the libraries afterwards.

### Method 1: The rendezvous structure

Every dynamically linked process on Linux contains a small data structure
maintained by the dynamic linker (`ld-linux.so`): the **rendezvous structure**,
declared as `r_debug` in `link.h`. It exists so that debuggers can find the list
of loaded shared libraries at runtime. The dynamic linker updates it every time
a library is loaded or unloaded via `dlopen` / `dlclose`.

`r_debug` contains a pointer to the head of a **linked list** (the `link_map`
chain). Each node in this list represents one loaded shared library and records
two things: the library's **name** (as a string pointer into the process's
memory) and its **load bias** (the difference between the address the library
was linked to use and the address where ASLR actually placed it). By following
the linked list from head to tail, a tool can enumerate every library in the
process.

ASLR (address space layout randomization) makes the address of `r_debug`
different in every process, so Chronon reaches it through a chain of well-known
ELF structures that are preserved in the core's memory.

`AT_PHDR` in the note gives the address of the program headers, and their
`PT_DYNAMIC` entry gives the dynamic section, which holds the process's dynamic
linking information. The dynamic linker fills in its `DT_DEBUG` entry at startup
with the address of `r_debug`, whose `r_map` field points to the first `link_map`.

Memory in a crashed process can be corrupt, so Chronon checks the chain as it
walks. If an `l_next` pointer loops back to a node it has already seen, or if the
chain exceeds 4,096 entries, the rendezvous method fails.

The method also fails if the core lacks a page it needs, because it reads only
the memory saved in the core. This happens in practice: the dynamic linker's own
entry can take its name from a string inside the main executable, on a read-only
page that the kernel leaves out by default. If you force the method with
`--lib-method rendezvous`, the error then looks like this:

```console
× Chronon couldn't open core file `core.2229887`.
help: Check that the core-file path is correct and readable.
╰─▶   • failed to read 256 bytes at address 0x41c5f8: Requested memory was
      │ not captured in the core
```

Rendezvous entries are **per-library**, not per-mapping. A shared library
typically has several memory mappings (one for executable code, one for
read-only data, one for writable data, sometimes a guard page between them), but
the linked list has just one entry per library with a single load bias. When
Chronon later needs to map an address back to a file offset, it must open the
on-disk ELF file and consult its load segments to figure out which part of the
library the address falls in.

### Method 2: NT_FILE

The `NT_FILE` note is a list that the **kernel** writes directly into the
core file. When creating a core dump, the kernel walks the process's
memory mappings (the same data it exposes via `/proc/<pid>/maps`) and
records every file-backed mapping as an entry in the note.

Each entry contains:

| Field | Description |
|-------|-------------|
| `start` | Start address in the process's virtual address space |
| `end` | End address (exclusive) |
| `page_offset` | File offset into the backing file, in pages. The note's header gives the page size |
| `path` | Null-terminated filesystem path |

This gives **per-mapping granularity**. Each entry corresponds to a
single memory-mapped region (one code segment, one read-only data
segment, or one writable data segment) with its own file offset, so turning an
address into a file offset takes one line of arithmetic:
`file_offset = (addr - start) + (page_offset * page_size)`.

<figure class="chr-fig">
<svg viewBox="0 0 420 238" role="img" aria-labelledby="link-map-title link-map-desc">
  <title id="link-map-title">One entry for a library, or one for each of its parts</title>
  <desc id="link-map-desc">The library libc.so.6 lies in memory in five parts: read-only, code, read-only, read-only, and writable data. The link_map list has one entry for it, which leads to the start. NT_FILE has five entries, one for each part, with the file offsets 0, 0x28000, 0x1c0000, 0x20e000, and 0x212000.</desc>
  <text class="t-title" x="54" y="16">LINK_MAP</text>
  <text class="t-title" x="210" y="16">IN MEMORY</text>
  <text class="t-title" x="364" y="16">NT_FILE</text>
  <text class="t-sm" x="364" y="36">file offset</text>
  <rect class="fig-panel" x="156" y="44" width="108" height="38"/>
  <text x="210" y="67.5">read-only</text>
  <rect class="fig-box fig-box--accent" x="318" y="49" width="92" height="28"/>
  <text class="t-mono" x="364" y="67.5">0x0</text>
  <path class="fig-line fig-line--accent" d="M318 63 H265.5" marker-end="url(#arrow-accent)"/>
  <rect class="fig-panel" x="156" y="82" width="108" height="38"/>
  <text x="210" y="105.5">code</text>
  <rect class="fig-box fig-box--accent" x="318" y="87" width="92" height="28"/>
  <text class="t-mono" x="364" y="105.5">0x28000</text>
  <path class="fig-line fig-line--accent" d="M318 101 H265.5" marker-end="url(#arrow-accent)"/>
  <rect class="fig-panel" x="156" y="120" width="108" height="38"/>
  <text x="210" y="143.5">read-only</text>
  <rect class="fig-box fig-box--accent" x="318" y="125" width="92" height="28"/>
  <text class="t-mono" x="364" y="143.5">0x1c0000</text>
  <path class="fig-line fig-line--accent" d="M318 139 H265.5" marker-end="url(#arrow-accent)"/>
  <rect class="fig-panel" x="156" y="158" width="108" height="38"/>
  <text x="210" y="181.5">read-only</text>
  <rect class="fig-box fig-box--accent" x="318" y="163" width="92" height="28"/>
  <text class="t-mono" x="364" y="181.5">0x20e000</text>
  <path class="fig-line fig-line--accent" d="M318 177 H265.5" marker-end="url(#arrow-accent)"/>
  <rect class="fig-panel" x="156" y="196" width="108" height="38"/>
  <text x="210" y="219.5">data</text>
  <rect class="fig-box fig-box--accent" x="318" y="201" width="92" height="28"/>
  <text class="t-mono" x="364" y="219.5">0x212000</text>
  <path class="fig-line fig-line--accent" d="M318 215 H265.5" marker-end="url(#arrow-accent)"/>
  <rect class="fig-box" x="4" y="27" width="100" height="34" rx="5"/>
  <text x="54" y="48.5">libc.so.6</text>
  <path class="fig-line" d="M104 44 H154.5" marker-end="url(#arrow)"/>
</svg>
<figcaption><code>link_map</code> says only where the library starts. <code>NT_FILE</code> gives the file offset of each part.</figcaption>
</figure>

### Why Chronon uses both methods {#why-both}

Each method works in cases where the other does not. `NT_FILE` comes from the
kernel, so it stays intact when a bug has corrupted the process's own memory,
which is often why the process crashed. However, not every core has the note:
kernels before Linux 3.7 do not write it.

Without `NT_FILE`, the rendezvous list can still name the shared
libraries. It cannot name the main executable, because the linker records an
empty name for it and Chronon takes that path from `NT_FILE`. A Python built as
a single executable therefore cannot be found in a core that lacks the note.

By default, Chronon tries both. `--lib-method` selects one of them:

| Method | Description |
|--------|-------------|
| `auto` (default) | Try rendezvous first, fall back to `NT_FILE` |
| `rendezvous` | Use the dynamic linker's `r_debug` structure |
| `nt-file` | Use the kernel's `NT_FILE` note |

The fallback in `auto` is silent and covers every failure: corrupted
memory, missing `DT_DEBUG`, or an unreadable address like the one above.

---

## Finding Python

Once the shared library list is built, Chronon selects the Python binary from it
by name. (For a live process, it inspects every loaded binary instead.)

CPython's runtime is either in the `python` executable itself or in a separate
`libpython` library, depending on
[how Python was built](process-lifecycle.md#sections-and-aslr). Chronon looks
for a `libpython` library first. If there is none, it looks for an executable
named `python`, with an optional version such as `python3.14`. A program that
embeds a static Python under another name is not recognized in a core file.

---

## Locating _PyRuntime in a core file

The [Process Lifecycle](process-lifecycle.md#finding-pyruntime) page
describes how Chronon finds it in a live process. In a core file, the shared
library list takes the place of `/proc/<pid>/maps`: it tells Chronon which file
contains Python and where it was loaded.

The steps are:

1. **Open the Python binary on disk.** The core dump does not preserve ELF
   section headers, which describe the internal layout of the binary: where
   each named section starts and how large it is. Only the on-disk file has
   them.

2. **Find the `.PyRuntime` section.** CPython defines a custom ELF
   section that holds the runtime state structure. The section header
   gives the section's address as it appears in the unloaded binary.

3. **Compute the load bias.** Because of ASLR, the binary was probably
   not loaded at the address it was linked for. The load bias is the offset between
   where the binary expected to be loaded and where it actually ended up.
   How this is computed depends on how the library was discovered:

      - From the **rendezvous** linked list: the base address in each
        entry *is* the load bias. The dynamic linker stores it directly.
      - From **NT_FILE**: the load bias is derived from the mapping's
        start address, file offset, and the matched load segment in the
        on-disk ELF.

4. **Final address: `load_bias + section_address`.** This gives the
   actual address of `_PyRuntime` in the dead process's memory, which
   Chronon can now read from the core dump.

From this point on, everything proceeds as it does for a live
process. Chronon reads the debug offsets from `_PyRuntime`, validates
the magic cookie, extracts the Python version, and walks the chain of
interpreters, threads, and frames to build the call stacks.

---

## The memory abstraction

Core dump analysis reuses all of the Python introspection code, because that
code never reads memory directly. Finding interpreters, traversing
thread lists, reading frame chains, decoding code objects, and parsing line
number tables are all written against an **abstract memory interface** (the
`ProcessMemory` trait) whose main operation is "read N bytes at address X."

For a live process, this operation is implemented with a system call
(`process_vm_readv` on Linux, `mach_vm_read_overwrite` on macOS) that
copies bytes from the target's address space. For a core file, it is the
segment lookup described in [Opening the core file](#opening-the-core-file).

Support for a new Python version is therefore added once, in the shared
debug-offset and frame-walking code, and applies to live processes and core
files alike.

!!! note "Writes are rejected"
    Writes to a core file always return an error. The one thing Chronon
    [writes to a live target](index.md#what-chronon-writes-to-the-target) is the
    frame cache bookmark, so that cache is off for core files. A single
    snapshot would not benefit from it.

---

## Reading missing pages from disk

A core file has gaps, and Chronon fills them from the original executable and
library files. The unmodified file pages that the kernel
[left out](#memory-segments) are mainly these:

- **Executable code** (`.text` segments): the machine code of the executable
  and the shared libraries.
- **Read-only data** (`.rodata` segments): constant data like string
  literals, jump tables, and type information.
- **Unwind tables** (`.eh_frame`): the rules for walking native stacks. Debug
  information (`.debug_*`) is never loaded into memory, so Chronon always reads
  it from the file on disk.

Python's own data
(interpreters, threads, frames, and code objects) lives in writable memory and is
normally present.

When a memory read fails because the address falls in an omitted region,
Chronon falls back to the **original file on disk**:

1. Chronon looks up which shared library the address belongs to, using
   the library list built during discovery.

2. It computes the corresponding offset within the library file. For
   per-mapping entries (from `NT_FILE`), this is a simple calculation
   using the mapping's start address and file offset, for example
   `0x7f3a001aac5c - 0x7f3a00028000 + 0x28000 = 0x1aac5c`.
   The byte keeps its distance from the start of the library, as the picture in
   [Address translation](modules-and-symbols.md#address-translation-svma-and-avma)
   shows. For per-library entries (from the rendezvous structure), Chronon opens the on-disk
   ELF file and searches its load segments to find the right one.

3. It reads the bytes from the library file at the computed offset.

Library files that have been opened are cached so that repeated reads
into the same library do not open and parse it again.

The fallback works only for memory that has a file behind it. If heap or stack
pages are missing, for example because the core file was truncated, their
contents are lost.

---

## Native unwinding from core files

When `--native` is passed, Chronon reconstructs the full native (C/C++/Rust)
call stack for each thread as well as the Python one, and
[merges the two](hybrid-merging.md). The `strlen` frame at the top of this page
comes from this step.

For a live process, the unwinder asks the operating system for a thread's
register state (via `ptrace` on Linux) and copies the thread's stack memory. For
a core file, both must be extracted from the file itself.

### Thread register state

The starting point for unwinding any call stack is the CPU register
state: where was the thread executing, and where was its stack? The
kernel preserves this in `NT_PRSTATUS` notes, one per thread.

The unwinder uses the same registers as in a live process, and
[Reading registers](native-unwinding.md#reading-registers) says what each one is for.
The thread ID is also embedded in the note, which lets Chronon correlate
each native thread with the corresponding Python thread state discovered
during the Python stack walk.

### Stack memory

With the registers in hand, the unwinder reads the thread's stack memory to
follow frame pointers and return addresses up the call chain. For core files, it
reads the stack through the same memory interface as everything else, which
resolves each address against the core dump's segments.

Thread stacks have no backing file, so nothing can replace a stack page
that is missing from the core. The Python stack can be lost with it: CPython
3.14, for example, keeps the entry frame of its frame chain on the native stack.

### Unwind tables

The unwinder also needs the
[DWARF unwind rules](native-unwinding.md#strategy-2-dwarf-unwinding) in the
`.eh_frame` section of each binary, which say where every function keeps its return
address.

Chronon reads these tables from the files in the shared library list,
creating one unwind module per executable mapping. The two kinds of library
entries are handled differently:

- **Per-mapping entries** (from `NT_FILE`): each entry already has
  precise address ranges, so each executable mapping becomes one unwind module,
  with base addresses computed from the corresponding load segment.

- **Per-library entries** (from the rendezvous structure): each library
  is expanded into one unwind module per executable load segment in the
  on-disk ELF, with addresses derived from the load bias.

After that, the unwinder walks each thread's stack using the same DWARF-based
frame unwinding engine used for live profiling. Symbolization (resolving raw
instruction addresses to function names, source files, and line numbers) also
works the same way, reading debug information from the on-disk library files.

---

## Putting it all together

For `chronon dump --core /path/to/core`, Chronon does the following:

1. Map the core file into memory, validate its header, and index its memory
   segments.
2. Build the shared library list with the [method](#why-both) that `--lib-method`
   selects.

3. Select the Python binary from the list, `libpython` first.
4. Open that file on disk, find the `.PyRuntime` section, and add the load bias.
5. Read the debug offsets at that address in the core, then walk the
   interpreters, threads, and frames.
6. With `--native`, read each thread's registers from `NT_PRSTATUS`, unwind its
   native stack, and merge the result with the Python frames.

`--native-only` prints the native frames without the merge. If it finds no
Python runtime, it goes from step 2 straight to the registers, so it
also works for programs without Python.

---

## Limitations

- **Linux only.** Core dump analysis reads Linux ELF core files. Library
  discovery needs either `NT_AUXV` or `NT_FILE`, and native stacks also need
  `NT_PRSTATUS`. macOS uses a different core dump format that Chronon
  does not support.

- **Same architecture.** Chronon reads the saved registers in the layout of the
  architecture it was built for, so analyze a core on the architecture that
  produced it.

- **Libraries must be on disk, unchanged.** Chronon needs the original
  executable and shared libraries [at their original paths](#using-it). For a core
  file from a container, mount the container's filesystem or copy the files out of
  it. If a library was updated after the crash, the results are wrong or the
  analysis fails.

- **Single snapshot.** A core dump captures one moment in time. You get one stack
  trace per thread, for the instant the process died (or was manually dumped),
  and no timeline or sample counts.

## See also

- [Guide: How-To Guides](../guide/how-to.md#how-to-analyze-a-core-dump)
- [Guide: CLI Reference](../guide/cli-reference.md)
- [Native Stack Unwinding](native-unwinding.md)
- [Modules and Symbols](modules-and-symbols.md)
