---
description: "How Chronon turns native addresses into function names, source files, and lines, and where it looks for debug symbols."
---

# Modules and Symbols

[Unwinding](native-unwinding.md) leaves the profiler with a list of raw
instruction addresses such as `0x7f3a0e234567`. This page explains how Chronon
turns each one into something readable, in two steps:

1. **Module discovery** finds the binary that the address belongs to. The
   unwinder needs this step too, because each binary carries its own unwind rules.
2. **Symbol resolution** finds the function name, source file, and line number.

It is written for users who see addresses where they expect names, and for
contributors to the native engine. If you only need better symbols, go to
[Finding debug info on Linux](#finding-debug-info-on-linux) or
[Finding symbols on macOS](#finding-symbols-on-macos). The resolved stack then
goes to [hybrid merging](hybrid-merging.md), which adds the Python frames.

---

## Knowing which binary each address belongs to

A running process has dozens of shared libraries loaded: libc, libpython, your C
extensions, the dynamic linker itself. Each one occupies its own range of memory
addresses and has its own
[`.eh_frame` section](native-unwinding.md#strategy-2-dwarf-unwinding) with unwind
rules. Before the unwinder can use an address, it must know which of these ranges
contains it.

### Initial discovery

On Linux, `/proc/<pid>/maps` lists every memory mapping in the target process,
with its address range and the file behind it:

```
7f3a0e200000-7f3a0e400000 r-xp 00000000 08:01 1234  /usr/lib/libc.so.6
7f3a0e800000-7f3a0e900000 r-xp 00000000 08:01 5678  /usr/lib/libpython3.12.so
```

The address `0x7f3a0e234567` falls in the first range, so it belongs to
`libc.so.6`. The first time the unwinder meets an address in a file, Chronon opens
it on disk and extracts what it needs for unwinding. Linux binaries use the
**ELF** format, which divides a file into named sections and groups them into
segments for loading. If the file is gone or unreadable, it uses the copy mapped
in the target's memory.

| Section | Purpose |
|---------|---------|
| `.eh_frame` | DWARF unwind rules (Call Frame Information) |
| `.eh_frame_hdr` | Sorted address index for binary search into `.eh_frame` |
| `.text` | Executable code range (base address for some DWARF pointer encodings) |
| `.got` | Global Offset Table (base address for some DWARF pointer encodings) |
| `PT_LOAD` segments | The parts of the file that are loaded into memory, for address translation |

Kernel pseudo-mappings (`[heap]`, `[stack]`, `[vdso]`) are skipped.

On macOS, the list comes from the **`dyld_all_image_infos`** structure, which the
dynamic linker (`dyld`) maintains in the target process's memory. Chronon
obtains its address via `task_info(TASK_DYLD_INFO)`, then reads the image
info array: one `dyld_image_info` entry per image, with its load address and a
pointer to its file path. For each image, Chronon reads the following sections
of its **Mach-O** data, the macOS counterpart of ELF, from the target's memory:

- `__unwind_info`: Compact Unwind, the primary unwind format on macOS
- `__eh_frame`: DWARF, used as fallback
- `__text`, `__stubs`, `__stub_helper`, and `__got`

If the loaded image cannot be read, Chronon opens the binary on disk and, in a fat
(universal) binary, selects the slice for the current architecture. The same
structure also drives [change detection](#detecting-newly-loaded-libraries).

### Address translation: SVMA and AVMA

The addresses inside a binary file are not the addresses in the running process.
The file assumes a preferred base address, but Address Space Layout Randomization
(ASLR) makes the operating system load it somewhere else on every run. Chronon
therefore works with two kinds of address:

- **SVMA** (Static Virtual Memory Address): the address as it appears
  in the binary file. `.eh_frame` rules and symbol tables use it.
- **AVMA** (Actual Virtual Memory Address): the address in the running
  process. The instruction pointer (RIP/PC) contains it.

Two base addresses connect them:

```
AVMA = SVMA - base_svma + base_avma
```

`base_svma` is the address of the first `PT_LOAD` segment in the ELF file, which
the linker assigned. `base_avma` is the load address from `/proc/<pid>/maps`,
which the operating system chose. For example, if a library is linked at
`base_svma = 0` and loaded at `0x7f3a0e200000`, the instruction pointer
`0x7f3a0e234567` has the SVMA `0x34567`. The unwinder looks up that value in
`.eh_frame`, and the symbol resolver looks it up in the symbol table.

<figure class="chr-fig">
<svg viewBox="0 0 420 212" role="img" aria-labelledby="file-offset-title file-offset-desc">
  <title id="file-offset-title">The same place in the process and in the file</title>
  <desc id="file-offset-desc">In the process, libc.so.6 starts at 0x7f3a0e200000, and the address 0x7f3a0e234567 lies 0x34567 bytes after it. In the file the library starts at 0, so the same place is 0x34567.</desc>
  <text class="t-title" x="164" y="16">IN THE PROCESS</text>
  <text class="t-title" x="308" y="16">IN THE FILE</text>
  <rect class="fig-panel" x="120" y="32" width="88" height="176"/>
  <rect class="fig-fill" x="120" y="32" width="88" height="100"/>
  <path class="fig-line fig-line--accent" d="M136 34 V130" marker-start="url(#arrow-accent)" marker-end="url(#arrow-accent)"/>
  <text class="t-mono t-accent t-start" x="146" y="86">0x34567</text>
  <path class="fig-line fig-line--accent fig-line--strong" d="M120 132 H208"/>
  <text x="164" y="176">libc.so.6</text>
  <rect class="fig-panel" x="264" y="32" width="88" height="176"/>
  <rect class="fig-fill" x="264" y="32" width="88" height="100"/>
  <path class="fig-line fig-line--accent" d="M280 34 V130" marker-start="url(#arrow-accent)" marker-end="url(#arrow-accent)"/>
  <text class="t-mono t-accent t-start" x="290" y="86">0x34567</text>
  <path class="fig-line fig-line--accent fig-line--strong" d="M264 132 H352"/>
  <text x="308" y="176">libc.so.6</text>
  <text class="t-mono t-end" x="116" y="36">0x7f3a0e200000</text>
  <text class="t-mono t-start" x="360" y="36">0x0</text>
  <text class="t-mono t-end" x="116" y="136">0x7f3a0e234567</text>
  <text class="t-mono t-start" x="360" y="136">0x34567</text>
</svg>
<figcaption>The addresses differ, but the distance from the start of the library is the same.</figcaption>
</figure>

Chronon computes this mapping for each module and updates it when libraries are
loaded or unloaded.

### Detecting newly loaded libraries

A program can load libraries at any time with `dlopen()`; importing a Python C
extension does this. Chronon must notice, or it meets addresses that belong to no
known module.

**On Linux**, Chronon watches **`r_debug`**, a structure that the dynamic linker
maintains for debuggers and profilers. To find it, Chronon parses the main
executable's ELF headers at startup: the `PT_DYNAMIC` segment, a table for the dynamic
linker, contains a `DT_DEBUG` entry with the address of `r_debug`.

The structure points to a **doubly-linked list** of `link_map` entries: the main
program first, then one per loaded library. Each entry contains a base address
(`l_addr`) and a file path (`l_name`).

Chronon remembers the last entry, the **tail**, and checks it again at each sample. If `l_next`
is no longer NULL, a library was loaded. If the tail describes a different image or
cannot be read, something else changed. In each case Chronon does the following:

1. Re-reads `/proc/<pid>/maps` and compares it with the known mappings.
2. Drops the state of the files that changed.
3. Records the new tail.

The `.eh_frame` data of a new library is loaded later, when an address in it is
first unwound.

Some changes do not show at the tail, such as a `dlclose()` in the middle of the
list, and some programs have no readable `r_debug`. For these, Chronon also
re-reads the maps once per second.

The `r_state` field says whether the linker is modifying the list at that moment.
Chronon reads the list only in the consistent state:

| State | Meaning |
|-------|---------|
| `RT_CONSISTENT` (0) | Safe to read the chain |
| `RT_ADD` (1) | `dlopen()` in progress; chain is being modified |
| `RT_DELETE` (2) | `dlclose()` in progress; chain is being modified |

**On macOS**, Chronon watches the `dyld_all_image_infos` structure from
[initial discovery](#initial-discovery). At each sample it reads the structure, one
small remote read, and compares two fields with their previous values:

- `infoArrayChangeTimestamp`, a counter that `dyld` increments whenever a library
  is loaded or unloaded. It exists from version 15 of the structure.
- `infoArrayCount`, the number of images. On older versions this is the only
  signal, and it misses a change that leaves the count the same.

If either has changed, Chronon re-reads the image array and updates its modules and
their unwind data. While `dyld` updates the array, it sets the array pointer to
NULL. Chronon then keeps the previous modules and tries again at the next check.

---

## Symbol resolution: turning addresses into names

With the module and the SVMA known, Chronon can look for a name. How much it finds
depends on what the binary still contains.

### How symbols work

A binary can describe its code at two levels of detail.

A **symbol table** gives function names. Each entry contains a name, a starting
address, and a size: "`process_data` starts at address `0x1000` and is 256 bytes
long". The profiler finds the entry whose range contains the address. ELF
binaries have up to two tables: `.symtab` for all symbols, including internal
functions, and `.dynsym` for dynamically linked (exported) symbols.

**DWARF debug info** gives source locations. The compiler writes it when invoked
with `-g`, into sections such as `.debug_info`, `.debug_line`, and
`.debug_abbrev`. They map instruction addresses to source files, line numbers, and
even columns: "addresses `0x1000` through `0x1003` correspond to line 42 of
`app.c`".

Debug info also reveals **inlined functions**. When the compiler inlines a call,
it copies the called function's code into the caller, so there is no `CALL`
instruction and no separate stack frame, and the symbol table shows only
`outer_function`. DWARF records the inlining, so the profiler can report that
address `0x1234` is really `inner_function` inlined into `outer_function`.

Many production binaries are **stripped** to make them smaller: the debug info,
and often `.symtab`, is removed. `.dynsym` stays, because the dynamic linker needs
it. The profiler can then still name *exported* functions such as `malloc` or
`PyObject_Call`, but not internal ones, and it has no source lines. To do better,
it must find the debug info somewhere else.

### Return address adjustment

Every address on the stack except the innermost one is a return address, and it
points to the instruction *after* the `CALL`. For symbol resolution, Chronon wants
the call itself. The next instruction can belong to another source line, or to
another function if the call was the last instruction of its function, as with a
call to `abort` that never returns.

Chronon therefore subtracts 1 from every return address before it looks it up. The
innermost address is the instruction pointer from the registers. It already points
to the current instruction and needs no adjustment.

<figure class="chr-fig">
<svg viewBox="0 0 420 216" role="img" aria-labelledby="return-address-title return-address-desc">
  <title id="return-address-title">Why Chronon subtracts 1 from a return address</title>
  <desc id="return-address-desc">The function check ends with a call. Its return address is the first instruction of next_function. The return address minus 1 lies in the call.</desc>
  <text class="t-end" x="104" y="60">check</text>
  <rect class="fig-panel" x="116" y="4" width="124" height="104"/>
  <path class="fig-line fig-line--code" d="M134 22 h72 M134 44 h52"/>
  <rect class="fig-box fig-box--accent" x="122" y="64" width="112" height="38" rx="5"/>
  <text x="178" y="88">call fail</text>
  <text class="t-end" x="104" y="164">next_function</text>
  <rect class="fig-panel" x="116" y="108" width="124" height="104"/>
  <rect class="fig-box" x="122" y="114" width="112" height="38" rx="5"/>
  <path class="fig-line fig-line--code" d="M134 133 h72 M134 172 h52 M134 194 h72"/>
  <text class="t-accent t-start" x="272" y="88">return address − 1</text>
  <path class="fig-line fig-line--accent" d="M266 83 H235.5" marker-end="url(#arrow-accent)"/>
  <text class="t-start" x="272" y="138">return address</text>
  <path class="fig-line" d="M266 133 H235.5" marker-end="url(#arrow)"/>
</svg>
<figcaption>After a call at the end of <code>check</code>, the return address is already in <code>next_function</code>. One byte back is the call.</figcaption>
</figure>

### Symbolization backends

Chronon resolves most symbols with the **wholesym** crate, on Linux and macOS.
wholesym parses the binary, reads DWARF debug info, expands inlined functions,
and can download debug files. When inline expansion is enabled (the default), one
address can produce several frames, such as `inner_fn` inlined into `middle_fn`
inlined into `outer_fn`, each with its own source location.

<figure class="chr-fig">
<svg viewBox="0 0 420 196" role="img" aria-labelledby="inlined-functions-title inlined-functions-desc">
  <title id="inlined-functions-title">One address in three functions</title>
  <desc id="inlined-functions-desc">The machine code of outer_fn contains the code of middle_fn, which contains the code of inner_fn. One address in the innermost part gives three frames: inner_fn on top, then middle_fn, then outer_fn.</desc>
  <text class="t-title t-start" x="4" y="16">MACHINE CODE</text>
  <text class="t-title t-start" x="296" y="16">FRAMES</text>
  <rect class="fig-box" x="4" y="30" width="196" height="162" rx="5"/>
  <text class="t-mono t-start" x="16" y="50">outer_fn</text>
  <rect class="fig-box" x="20" y="62" width="164" height="114" rx="5"/>
  <text class="t-mono t-start" x="32" y="82">middle_fn</text>
  <rect class="fig-box fig-box--accent" x="36" y="94" width="132" height="66" rx="5"/>
  <text class="t-mono t-start" x="48" y="114">inner_fn</text>
  <circle class="fig-dot" cx="142" cy="138" r="5"/>
  <path class="fig-line fig-line--accent" d="M142 138 H278 M288 30 H278 V192 H288"/>
  <text x="239" y="128">address</text>
  <rect class="fig-box fig-box--accent" x="296" y="30" width="120" height="48" rx="5"/>
  <text class="t-mono" x="356" y="58.5">inner_fn</text>
  <rect class="fig-box" x="296" y="87" width="120" height="48" rx="5"/>
  <text class="t-mono" x="356" y="115.5">middle_fn</text>
  <rect class="fig-box" x="296" y="144" width="120" height="48" rx="5"/>
  <text class="t-mono" x="356" y="172.5">outer_fn</text>
</svg>
<figcaption>The compiler copied the small functions into the big one, so one address lies in all three.</figcaption>
</figure>

Parsing DWARF for a large binary is slow. On Linux, Chronon therefore prefers a
**GSYM** file when there is one: a compact, address-sorted symbol table, converted
from DWARF ahead of time, that can be memory-mapped and searched directly. With
full native symbols, Chronon tries a GSYM file first, then a debug file, then the
binary itself.

An installed GSYM file comes before the GSYM cache. It can be beside the binary, in a
`.debug` directory there, or
under the configured [debug directories](#local-build-id-directories). The GSYM cache
belongs to one user and finds a file by its **Build ID**, an identifier that the linker
writes into the binary. wholesym handles the steps after that, with the debug files
described in [Finding debug info on Linux](#finding-debug-info-on-linux). If it finds
nothing, Chronon reads the function names in the binary's own symbol table. A frame
that still has no name appears as module and offset, for example `<libc.so.6+0x2a600>`.

<figure class="chr-fig">
<svg viewBox="0 0 420 228" role="img" aria-labelledby="symbol-sources-title symbol-sources-desc">
  <title id="symbol-sources-title">Where the name of a native function comes from</title>
  <desc id="symbol-sources-desc">Chronon tries a GSYM file, then a debug file, then the binary itself. The first two give the name and the source line, the binary often only the name. If nothing is found, the frame shows the module and the offset.</desc>
  <rect class="fig-box fig-box--accent" x="4" y="4" width="176" height="40" rx="5"/>
  <text x="92" y="29">GSYM file</text>
  <text class="t-start" x="200" y="29">name and source line</text>
  <path class="fig-line" d="M92 44 V62.5" marker-end="url(#arrow)"/>
  <rect class="fig-box fig-box--accent" x="4" y="64" width="176" height="40" rx="5"/>
  <text x="92" y="89">debug file</text>
  <text class="t-start" x="200" y="89">name and source line</text>
  <path class="fig-line" d="M92 104 V122.5" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="4" y="124" width="176" height="40" rx="5"/>
  <text x="92" y="149">the binary itself</text>
  <text class="t-start" x="200" y="149">often only the name</text>
  <path class="fig-line" d="M92 164 V182.5" marker-end="url(#arrow)"/>
  <rect class="fig-box fig-box--muted" x="4" y="184" width="176" height="40" rx="5"/>
  <text x="92" y="209">nothing found</text>
  <text class="t-mono t-start" x="200" y="209">libc.so.6+0x2a600</text>
</svg>
<figcaption>Chronon tries these from top to bottom. The last ones tell it less.</figcaption>
</figure>

`--native-symbols` selects how much of this work Chronon does:

| Setting | Reads | Lines and inlined functions | Contacts debuginfod |
|---------|-------|-----------------------------|---------------------|
| `full` (default) | All the sources above | Yes | If `DEBUGINFOD_URLS` is set |
| `functions` | Function names from a local debug file, or from the binary's symbol table if there is none | No | No |
| `dynsym` | Exported names from the binary's `.dynsym` table | No | No |

**Filling the GSYM cache.** Chronon always looks in the cache, but writes to it
only with `--with-gsym` or `CHRONON_WITH_GSYM=true`. When a binary has no GSYM
file, Chronon then keeps using DWARF and queues the binary for conversion. One
child process at a time does the work, at niceness 19 and with limits on CPU time,
memory, output size, and core dumps. Conversion and cache pruning therefore stay
outside the profiler process.

The child checks the finished file and its Build ID before it publishes the file.
Chronon checks for new files at the start of each batch of samples, discards the
DWARF results that a new file replaces, and uses the file from then on. An open
file stays valid even if pruning deletes it.

The cache is in `CHRONON_GSYM_CACHE_DIR` if set, then in the build-time
`CHRONON_DEFAULT_GSYM_CACHE_DIR`, then in the XDG cache directory. Standard builds
use XDG.

**For contributors.** The `wholesym` dependency is an alias for a published fork,
`wholesym-stackpulse`, which preserves source columns, function start positions,
and symbol handles. Its API is async; Chronon runs it on a dedicated
single-threaded runtime, so the rest of the profiler stays synchronous. wholesym
receives an SVMA on Linux and an offset from the module's load address on macOS.
With `--perf`, the symbolizers of all recorded processes share each open GSYM
file and release it with the last image that uses it.

#### Symbol maps and lazy loading

wholesym keeps one **symbol map** per binary. Chronon loads a map the first time
it needs a symbol from that binary and caches it by module path. When the set of
modules changes, it evicts the maps of removed or replaced modules and keeps the
others, so a `dlopen` in the target does not force every library to be parsed
again.

### Finding debug info on Linux

Linux distributions usually ship stripped binaries and put the debug info in
separate files. Chronon looks for the file that matches a binary by Build ID, by
debug link, and on a debuginfod server. If you use a server, it comes before some
of the local files: see [Debuginfod](#debuginfod).

!!! tip "Getting better symbols"
    - **Install debug packages** for your system libraries (e.g., `libc6-dbg` on
      Debian/Ubuntu, `glibc-debuginfo` on Fedora).
    - **Set `DEBUGINFOD_URLS`** to fetch debug info automatically:
      `export DEBUGINFOD_URLS=https://debuginfod.elfutils.org/`
    - **Compile C extensions with `-g`** to include debug info in your
      own code.
    - **Use `-fno-omit-frame-pointer`** to give the unwinder a fallback for
      code without usable unwind information.

#### Local `.build-id` directories

The linker embeds a **Build ID** in most ELF binaries: a unique identifier,
typically a SHA-1 hash, that stays the same when the binary is stripped. Debug
packages use it to name their files, so a binary and its debug info can be matched
even across machines:

```
/usr/lib/debug/.build-id/00/db9c4d7f584f8f....debug
```

This is the file for Build ID `00db9c4d7f584f8f...`: the first two hex characters
are the directory and the rest is the filename. GDB uses the same convention, so
debug packages installed for GDB work with Chronon too.

Chronon takes the list of debug directories from the first of these that is set:

1. **`CHRONON_DEBUG_DIRS`** (runtime environment variable): a
   colon-separated list of directories, for debug files in a custom location.
2. **`CHRONON_DEFAULT_DEBUG_DIRS`** (build-time constant): compiled into the
   binary, for organizations that keep debug files in a non-standard location
   across their fleet.
3. **`/usr/lib/debug`** (default): the location that most Linux distributions use.

If no Build ID file matches, Chronon follows the binary's `.gnu_debuglink`
section, which names a debug file. Chronon looks for that file next to the binary,
in a `.debug` directory there, and under `/usr/lib/debug`, and checks its CRC.

#### Debuginfod

Chronon can download debug files from a **debuginfod** server, an HTTP service
that distributes debug info by Build ID. Set `DEBUGINFOD_URLS` to a
space-separated list of servers to enable it:

```bash
export DEBUGINFOD_URLS="https://debuginfod.ubuntu.com"
```

With this variable set, Chronon asks the server before it uses a debug file from a
custom debug directory, a file named by `.gnu_debuglink`, or the debug info in the
binary itself. If the server has a file for that Build ID, Chronon uses that file.
A file under `/usr/lib/debug/.build-id` still comes before the server. To use only
local files, leave `DEBUGINFOD_URLS` unset.

Downloaded files are kept for later runs. The cache directory is
`CHRONON_DEBUGINFOD_CACHE_DIR` if set, then `$XDG_CACHE_HOME/chronon/debuginfod`,
then `$HOME/.cache/chronon/debuginfod`, and a temporary directory as a last
resort.

### Finding symbols on macOS

On macOS, the path of a module decides how Chronon finds its symbols.

**User binaries and third-party libraries** go through wholesym, which parses the
Mach-O binary, reads its symbol table, and looks up DWARF debug info in dSYM
bundles. It can use Spotlight to find a dSYM bundle that is not next to the
binary. In a fat (universal) binary, it uses the slice for the running
architecture. If wholesym finds nothing, Chronon falls back to the binary's own
symbol table.

**System libraries**, which are all paths under `/usr/` or `/System/`, need a
different approach. Since macOS Big Sur, their `.dylib` files no longer exist on
disk: `/usr/lib/libSystem.B.dylib` is a virtual path that the dynamic linker
resolves from the **dyld shared cache**, a root file and subcaches that contain
the system libraries pre-linked together. Chronon looks there first, then on disk,
and does not use wholesym for these modules.

To read the cache, Chronon tries the root file for each architecture variant, such
as `dyld_shared_cache_arm64e` on Apple Silicon or `dyld_shared_cache_x86_64h` on
Intel. It memory-maps the root file and every subcache declared in its header,
including `.dylddata`, `.dyldlinkedit`, and the optional `.symbols` file, then
finds the image that matches the module path. From that image it builds a table of
function start addresses and names.

User code therefore gets source files and line numbers from its dSYM bundles,
while system libraries get function names.

!!! note "Function starts"
    A Mach-O symbol has no size, so an address between two symbols could be
    attributed to the wrong function. Mach-O binaries also contain an
    `LC_FUNCTION_STARTS` load command: a compressed list of function entry points,
    each stored as the distance from the previous one (ULEB128 deltas). Chronon
    uses it to establish where each function ends. In the shared cache, this data
    comes from the subcache that contains `__LINKEDIT`.

### Symbol names and mangling

Compilers encode C++ and Rust names into **mangled** symbols that carry the
namespace and argument types. Chronon demangles them before it writes them to a
profile: `_ZN4demo4Work4spinIdEET_S2_` appears as
`demo::Work::spin<double>(double)`. C functions keep their plain names (`malloc`,
`PyObject_Call`), but one leading underscore is removed, so
`_PyEval_EvalFrameDefault` appears as `PyEval_EvalFrameDefault`.

On macOS, names that come from the shared cache or from a binary's own symbol
table are not demangled. Chronon only removes their leading underscore.

### Python runtime filtering

A native stack contains many frames from the interpreter itself, such as
`PyEval_EvalFrameDefault`, `PyObject_Call`, and `cfunction_call`. They are
accurate but noisy: they are the *mechanism* by which Python executes your code.
By default, [hybrid merging](hybrid-merging.md) removes them and puts the
corresponding Python frames in their place. `--show-python-runtime` keeps the
runtime frames that have no Python counterpart.

The native unwinder makes this possible by tagging each frame, from the module
that owns its address, as "Python runtime" or "not Python runtime". The merge
works from that tag, so the removed frames never need symbols.

### Native bootstrap filtering

Every stack starts in the C library or the dynamic linker, in functions such as
`__libc_start_main` or `start_thread` that say nothing about your program. Chronon
recognizes these entry points for glibc, musl, and macOS and trims them from the
outer end of the stack. It removes only an unbroken run at that end, and it keeps
a stack that consists of nothing else.

### Symbol caching

Symbol resolution is expensive, because it parses binaries, reads DWARF, and can
involve a download. A profiler sees the same addresses over and over:
a hot function produces the same few in thousands of samples. Chronon uses two
caches:

- **Addresses.** The result for each AVMA is kept in a hash map. The first sample
  with an address pays for the full lookup, and later ones copy a reference to the
  result.
- **Modules.** Each symbol map is kept by path, so a binary is parsed once.

When libraries are loaded or unloaded, Chronon drops the cached addresses and
symbol maps of the modules that changed, because their addresses may now belong to
something else. An `exec` clears both caches. After the first few hundred samples,
nearly all lookups are cache hits, and the cost of symbolization per sample
approaches zero.

## See also

- [Hybrid Merging](hybrid-merging.md): the next step, which adds the Python frames
- [How to set up debug symbols](../guide/how-to.md#how-to-set-up-debug-symbols)
- [Native Stack Unwinding](native-unwinding.md)
