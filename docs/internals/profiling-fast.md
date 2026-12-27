---
description: "How bulk reads, the frame cache, and the code object cache keep the cost of each sample low."
---

# Profiling Fast

Chronon reads another process's memory to collect Python stack traces. Every memory
read is a system call (`process_vm_readv(2)` on Linux, `mach_vm_read_overwrite()` on
macOS), and each one costs roughly **1 microsecond**. A single stack trace with 50
frames needs 50 frame reads and 50 code object reads. The two names and the line table of
each frame take two reads each, one for the length and one for the content. Without
optimization, that is 400 system calls and 400 microseconds per sample, which caps
throughput at roughly 2,500 samples/sec.

With the optimizations described on this page, Chronon achieves
**almost 1M samples/sec**.

<figure class="chr-fig">
<svg viewBox="0 0 338 180" role="img" aria-labelledby="read-counts-title read-counts-desc">
  <title id="read-counts-title">Reads for one sample of a stack with 50 frames</title>
  <desc id="read-counts-desc">Without optimization, one sample takes 400 reads. On Python 3.14 it takes 5, and on Python 3.15 it takes 1.</desc>
  <text class="t-start" x="10" y="18">Without optimization</text>
  <text class="t-end" x="328" y="18">400 reads</text>
  <path class="fig-line fig-line--dots" d="M12 32 H325.7 M12 38.4 H325.7 M12 44.8 H325.7 M12 51.2 H325.7 M12 57.6 H325.7 M12 64 H325.7 M12 70.4 H325.7 M12 76.8 H325.7"/>
  <text class="t-start" x="10" y="110">Python 3.14</text>
  <text class="t-end" x="328" y="110">5 reads</text>
  <path class="fig-line fig-line--dots" d="M12 124 H37.7"/>
  <text class="t-start" x="10" y="158">Python 3.15</text>
  <text class="t-accent t-end" x="328" y="158">1 read</text>
  <circle class="fig-dot" cx="12" cy="172" r="2.5"/>
</svg>
<figcaption>Each dot is one read, for a stack of 50 frames.</figcaption>
</figure>

The counts for 3.14 and 3.15 are averages, measured on Linux with a sleeping thread after
the caches had filled.

This page assumes the frame walk that [Sampling Python](sampling-python.md) describes.

The optimizations fall into two groups. Some make each read carry more useful data, and
the others remember what a previous sample already found:

| Mechanism | Reused across samples | Work avoided |
| --- | --- | --- |
| Short and batched reads | No | Reading unused fields, and separate calls for the first structures |
| Stack-chunk copy | No | Per-frame remote reads within one walk |
| Frame cache | Per Python thread state | Walking and rebuilding unchanged callers |
| Code-object cache | Per code-object address/generation | Parsing metadata for frames that were walked |
| Location cache | Per code object and bytecode offset | Re-decoding compressed line tables |
| TLBC cache | Per code object and TLBC generation | Finding free-threaded bytecode copies |
| String interner | Session-wide | Duplicate function-name and filename allocations |

---

## Smaller and fewer reads

Chronon does not read bytes that it will not use. The debug offsets say where each
CPython field is, so Chronon computes the last byte it needs from `InterpreterState`
and `PyThreadState` and reads only up to that point.

On Linux, one `process_vm_readv(2)` call can read several unrelated ranges. Where the
[frame cache](#the-frame-cache) works, Chronon knows from the previous sample which
thread state comes first and which frame was on top. The next sample reads the
interpreter state, that thread state, and that frame in one call. If the guess was
right, three reads became one. If it was wrong, Chronon discards the extra data and
reads the structures one by one, so a wrong guess costs time but cannot change the
result.

---

## Stack chunks

Python frames are allocated in a per-thread **data stack**, a linked
list of large contiguous memory regions called **stack chunks**. Each
chunk is a separate allocation, 16 KiB by default. Frames within a chunk are packed
contiguously; the `previous` pointer on each frame points to the caller,
which may be in the same chunk or in the previous one.

Reading each frame on its own takes one system call per frame. Chronon **copies whole
stack chunks** in one call each, and then follows the frame chain inside its local copy:

<figure class="chr-fig">
<svg viewBox="0 0 420 212" role="img" aria-labelledby="chunk-read-title chunk-read-desc">
  <title id="chunk-read-title">Four reads, or one read for the whole chunk</title>
  <desc id="chunk-read-desc">The same four frames twice: split, read_row, parse and main. Read frame by frame, they take four reads to reach Chronon. As one stack chunk, they take one read.</desc>
  <text class="t-start" x="8" y="18">Frame by frame</text>
  <rect class="fig-box" x="8" y="44" width="86" height="26" rx="5"/>
  <text class="t-mono" x="51" y="61">split()</text>
  <path class="fig-line" d="M94 57 H121" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="8" y="78" width="86" height="26" rx="5"/>
  <text class="t-mono" x="51" y="95">read_row()</text>
  <path class="fig-line" d="M94 91 H121" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="8" y="112" width="86" height="26" rx="5"/>
  <text class="t-mono" x="51" y="129">parse()</text>
  <path class="fig-line" d="M94 125 H121" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="8" y="146" width="86" height="26" rx="5"/>
  <text class="t-mono" x="51" y="163">main()</text>
  <path class="fig-line" d="M94 159 H121" marker-end="url(#arrow)"/>
  <rect class="fig-box" x="122" y="34" width="68" height="148" rx="7"/>
  <text x="156" y="112.5">Chronon</text>
  <text x="99" y="204">4 reads</text>
  <text class="t-start" x="218" y="18">Whole chunk</text>
  <rect class="fig-box fig-box--accent" x="218" y="34" width="100" height="148" rx="7"/>
  <rect class="fig-box" x="225" y="44" width="86" height="26" rx="5"/>
  <text class="t-mono" x="268" y="61">split()</text>
  <rect class="fig-box" x="225" y="78" width="86" height="26" rx="5"/>
  <text class="t-mono" x="268" y="95">read_row()</text>
  <rect class="fig-box" x="225" y="112" width="86" height="26" rx="5"/>
  <text class="t-mono" x="268" y="129">parse()</text>
  <rect class="fig-box" x="225" y="146" width="86" height="26" rx="5"/>
  <text class="t-mono" x="268" y="163">main()</text>
  <path class="fig-line fig-line--accent fig-line--strong" d="M319 108 H344" marker-end="url(#arrow-bold)"/>
  <rect class="fig-box" x="345" y="34" width="68" height="148" rx="7"/>
  <text x="379" y="112.5">Chronon</text>
  <text class="t-accent" x="315" y="204">1 read</text>
</svg>
<figcaption>One read brings every frame in the chunk.</figcaption>
</figure>

Walking the frames in the local copies needs no further system calls. A deep stack gains
the most, because a chunk holds many frames.

Chronon reads the `datastack_chunk` pointer from the thread state and copies the
chunk at the default size. The chunk's header holds its actual size. If that differs
from the default, Chronon reads the chunk again with the correct size. It then
follows the `previous` pointer in the chunk header to the next chunk and repeats
until `previous` is NULL. Once all chunks are local, locating a given frame means
finding which chunk's payload range contains its address and parsing the frame data
there.

Corrupted remote memory could cause runaway reads, so Chronon enforces safety limits:
a maximum chunk size of 64 MiB, a maximum of 1,024 chunks per thread, a maximum of
1,536 frames per walk, and cycle detection that stops the walk if a chunk's
`previous` pointer points back to itself.

---

## The frame cache

Most samples find threads in the same call stack as the previous sample.
A thread blocked on `socket.recv()`, waiting for a database query, or
spinning in a tight computation loop will have an identical stack for
thousands of consecutive samples. At 1,000 Hz, a function that takes
100 ms to complete is sampled about 100 times with the same stack
trace. Reading 50 frames from remote memory each time is pure waste.

Caching the last stack per thread is the obvious idea, but detecting
*what changed* is the hard part. Functions call and return between samples, and the
profiler gets no notification. Remembering the top frame's address and comparing it
next time catches only the simplest case.

Consider what happens when three functions return and two new ones are called between
samples: the top frame address is completely different, yet most of the stack
underneath is exactly the same. To find where the old and new stacks overlap, Chronon
would have to walk the entire chain again, which is the very work that the cache
should avoid. What it needs is a way to know, from a single cheap read, **where the
unchanged part of the stack begins**. It cannot find this out alone: the target has
to cooperate.

Python 3.15 and Chronon's patched 3.12 runtime provide this cooperation, so the
frame cache works only there. On 3.13 and 3.14, Chronon copies the
stack chunks and walks the full stack for every sample. `--no-cache` turns the
frame cache off.

This is the one place in normal sampling where Chronon **writes** to the target's
memory. The mechanism is a frame address and sequence counter in each thread's state,
called `last_profiled_frame` and `last_profiled_frame_seq`. Together they work like a
bookmark left between the pages of a book.

### The bookmark protocol

On the first sample Chronon writes the thread's top frame to
`tstate->last_profiled_frame`. On later samples, when the top has changed, it writes
the new top **before reading that frame or copying the stack chunks**. This ordering
ensures CPython cannot return through the new top in the gap between Chronon's stack
read and bookmark write.

Between samples, functions return and new functions are called. Every time CPython
pops a frame off the stack, it checks whether the bookmark points to that frame. If
it does, CPython moves the bookmark to the caller. On ordinary eval-loop
returns this keeps the bookmark on a live caller. Some transitions into and out of
generators and [entry frames](sampling-python.md#which-frames-to-include) can
temporarily leave it on a frame that is no longer usable, which is why Chronon treats
the bookmark as a candidate boundary and validates it against live frame data before
reuse.

In the following example, `split()` is running when Chronon takes its first sample, at
the end of a chain of calls that starts at `main()`. Then `split()` returns to
`read_row()`, which calls `to_float()`. The newest call is on top:

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 340 236" role="img" aria-labelledby="bookmark-title bookmark-desc">
  <title id="bookmark-title">What the bookmark saves at the next sample</title>
  <desc id="bookmark-desc">A stack with the newest call on top: split, read_row, parse and main. At sample 1 the bookmark is on split. The program runs on: split returns, the bookmark moves to read_row, and read_row calls to_float. At sample 2 Chronon moves the bookmark to to_float, then reads to_float and read_row, down to the old bookmark. It takes parse and main from the cache.</desc>
  <text class="t-off t-start" x="8" y="18">sample 1</text>
  <text class="t-off" x="170" y="18">the program runs on</text>
  <text class="t-off t-end" x="332" y="18">sample 2</text>
  <g class="fig-out-2"><text class="t-accent t-start" x="8" y="18">sample 1</text></g>
  <g class="fig-in-2"><g class="fig-out-4"><text class="t-accent" x="170" y="18">the program runs on</text></g></g>
  <g class="fig-in-4"><text class="t-accent t-end" x="332" y="18">sample 2</text></g>
  <g class="fig-out-2">
    <rect class="fig-box" x="8" y="40" width="212" height="40" rx="5"/>
    <text class="t-mono t-start" x="22" y="64">split()</text>
  </g>
  <g class="fig-in-3">
    <rect class="fig-box" x="8" y="40" width="212" height="40" rx="5"/>
    <text class="t-mono t-start" x="22" y="64">to_float()</text>
  </g>
  <rect class="fig-box" x="8" y="90" width="212" height="40" rx="5"/>
  <text class="t-mono t-start" x="22" y="114">read_row()</text>
  <rect class="fig-box" x="8" y="140" width="212" height="40" rx="5"/>
  <text class="t-mono t-start" x="22" y="164">parse()</text>
  <rect class="fig-box" x="8" y="190" width="212" height="40" rx="5"/>
  <text class="t-mono t-start" x="22" y="214">main()</text>
  <g class="fig-in-4">
    <path class="fig-box fig-box--muted" d="M225 110 L239 96 H332 V124 H239Z"/>
    <g class="fig-in-4" style="--at:1">
      <text class="t-off" x="285" y="114.5">old place</text>
      <rect class="fig-box fig-box--accent" x="8" y="40" width="212" height="40" rx="5"/>
      <text class="t-accent t-end" x="206" y="64.5">read</text>
      <rect class="fig-box fig-box--accent" x="8" y="90" width="212" height="40" rx="5"/>
      <text class="t-accent t-end" x="206" y="114.5">read</text>
      <text class="t-off t-end" x="206" y="164.5">cached</text>
      <text class="t-off t-end" x="206" y="214.5">cached</text>
    </g>
  </g>
  <g class="fig-move-2" style="--y:50px">
    <g class="fig-move-4" style="--y:-50px">
      <path class="fig-box fig-box--accent" d="M225 60 L239 46 H332 V74 H239Z"/>
      <text x="285" y="64.5">bookmark</text>
    </g>
  </g>
</svg>
<figcaption>Between samples, the bookmark follows the returns. Sample 2 moves it to the top and reads down to its old place.</figcaption>
</figure>

When the second sample starts, the bookmark is on `read_row()`, the most recent call that
has been on the stack since the first one.

Each pop that advances the bookmark also increments
`last_profiled_frame_seq`. The sequence distinguishes the original frame from
a later frame that happens to reuse the same address.

In a process that was never profiled, the pointer is NULL. It never matches the
frame being popped, so the only cost is one comparison per frame pop. Chronon does
not clear the bookmark when it stops, because the thread may have exited and its
memory may have been freed. CPython then keeps moving it as frames return.

On the next sample, Chronon reads back `current_frame` and the bookmark pair.
It compares the bookmark address and sequence with the thread's **slot**, the cache
entry that holds the last stack of that thread. The result selects one of three paths.

### Unchanged-top fast path

Chronon takes this path when `current_frame == last_profiled_frame` and the sequence
still matches the cached slot. The stack has not popped past the bookmarked top
frame, so its cached callers are candidates for reuse. If functions return and new
calls reuse the same address, the changed sequence prevents a false match.

In the example, this is a second sample taken while `split()` is still running. The
[combined read](#smaller-and-fewer-reads) at the start of the sample has usually
fetched `split()` already. If the thread state that came with it still names that
frame as the top, Chronon needs no separate read of the bookmark and no copy of the
stack chunks. Otherwise it reads the bookmark and the top again before it accepts the
cached callers. Either way, `split()` is parsed fresh because it may have advanced to
another line; only its callers come from the cache.

### Changed-top reuse

`last_profiled_frame` does not match the current top, but Chronon finds it in
the old cached address list and the sequence advanced by the expected number
of frame pops. Chronon bookmarks the new top before reading it, reads the frames from
there through the old bookmark, and checks that the last one still has the cached caller.

In [the example](#the-bookmark-protocol), Chronon reads `to_float()` and `read_row()`,
and takes `parse()` and `main()` from the cache. `read_row()` is **not** reused even
though it appears in both samples. It has run since the last sample: `split()` returned
to it, and it moved on to the line that calls `to_float()`. Its cached line number is
therefore stale. `parse()` and `main()` have not moved, because each is still waiting for
the same call to return, so their cached entries are still right. Chronon revalidates the
bookmark pair before accepting the cached callers.

### Cache miss

Nothing in the cache can be reused. The bookmark is NULL, the thread state has no
slot, the old slot does not contain the bookmarked frame, or the sequence does not
match. Chronon bookmarks the current top when necessary, walks the full stack,
validates it, and stores it when capacity permits.

Each cache slot stores the list of frame addresses (for lookup), their raw
caller links and walked depths (for validation and limits), and the parsed
frame data (shared via reference counting on stable hits). The default holds
32 thread-state slots and up to 2,048 emitted frames per slot. Slots are
evicted only under pressure, and slots used in the current or immediately
previous sampling pass are protected from eviction to avoid thrashing.
New CPython thread states start with a null bookmark, so a recycled thread-state
address cannot validate an old slot before Chronon replaces it.

---

## The code object cache

Every frame points to a code object, the compiled form of a function. The fields that
Chronon needs from it (the name, the source file, and the line table) never change
once the object exists, so they can be cached. But code objects can be **destroyed**,
and their addresses can be **reused**.

Consider this Python code:

```python
for name in ["alice", "bob", "charlie", "dave"]:
    greet = eval(f"lambda x: f'hello {name}: {{x}}'")
    greet("hi")
```

Each iteration of the loop compiles a **new** lambda code object. When
the next iteration rebinds `greet`, the previous lambda's code object
is destroyed and its memory freed. The allocator can then place another
code object at the same address. With Python 3.14 and 3.15, the lambda for
`"dave"` got the address of the one for `"alice"`. A cache that looked only at
the address would take the new code object for the old one. For two different
functions, the profile would then show the wrong name and the wrong line numbers.

<figure class="chr-fig">
<svg viewBox="0 0 340 142" role="img" aria-labelledby="reused-address-title reused-address-desc">
  <title id="reused-address-title">One address, two functions</title>
  <desc id="reused-address-desc">Chronon's cache holds the lambda for alice at address 0x1234, read when the counter was 10. In the target, the lambda for dave is now at the same address, and the counter is 16.</desc>
  <text class="t-start" x="8" y="18">In the cache</text>
  <rect class="fig-box" x="8" y="30" width="152" height="62" rx="5"/>
  <text class="t-mono" x="84" y="55">0x1234</text>
  <text class="t-mono" x="84" y="77">"alice"</text>
  <rect class="fig-box" x="36" y="106" width="96" height="30" rx="5"/>
  <text x="84" y="125.5">counter 10</text>
  <text class="t-start" x="180" y="18">In the target now</text>
  <rect class="fig-box" x="180" y="30" width="152" height="62" rx="5"/>
  <text class="t-mono" x="256" y="55">0x1234</text>
  <text class="t-mono" x="256" y="77">"dave"</text>
  <rect class="fig-box fig-box--accent" x="208" y="106" width="96" height="30" rx="5"/>
  <text x="256" y="125.5">counter 16</text>
</svg>
<figcaption>Same address, different function: only the counter tells Chronon.</figcaption>
</figure>

On Python 3.14+ and Chronon's patched 3.12 runtime, CPython exposes a
code-object **generation counter** that changes when code objects are
destroyed. Each turn of the loop above destroys two: the previous lambda, and the one
that `eval()` compiled around it. Python 3.13 has no such counter, so a reused address can
report the
old function there. Chronon reads this generation on each sample. When it changes,
the entire code object cache is cleared. This is rare after startup, when most
modules have been loaded. Dynamic `import` or `exec()` during profiling may trigger
a flush as old code is collected, but the cache quickly repopulates with the
hot code objects on subsequent samples.

Parsing a code object requires multiple remote reads: the struct itself (the first
256 bytes), the qualified name string, the filename string, and the linetable (which
can be several KB). On cache hit, all of this is skipped. The cache operates at two
levels: first, it maps a code object's address to its function name, filename, first
line number, and linetable; second, it maps (code object, bytecode offset) pairs to
resolved source locations (line, column), avoiding re-parsing the compressed
linetable for the same bytecode position twice.

---

## Free-threaded Python

In a free-threaded build from Python 3.14 on, each thread can run its own copy of a
function's bytecode. To turn an instruction pointer into a line number, Chronon must
first find the copy that the thread is using, through the code object's `co_tlbc` array.
[Thread-local bytecode caches](sampling-python.md#thread-local-bytecode-caches-tlbc)
explains the lookup and why CPython needs the copies.

### Finding the bytecode copy

Without a cache, that lookup adds **two extra remote reads** per frame on top of the
normal code object reads: one for the size of the array and one for its contents. For
a 50-frame stack, that is 100 more system calls.

The array can be cached because an entry **does not change once it is set** for a
given thread index. When thread 1 first executes a function, CPython allocates a
bytecode copy and stores its address in `co_tlbc[1]`. That slot never changes for the
lifetime of thread 1. So once Chronon reads a `co_tlbc` array, it can cache the whole
array under the code object's address. On later samples, a local hash table lookup
replaces the two remote reads.

### When thread indices are reused

Thread indices can be **reused**. When thread 5 exits, CPython may assign index 5 to
a newly created thread. The new thread gets its own bytecode copies at completely
different addresses, but the cached TLBC array still holds the old thread 5's
pointers. Using those stale pointers would produce wrong line numbers.

CPython tracks a **TLBC generation counter** that increments whenever
threads are created or destroyed. Chronon reads this counter on every
sample and clears the whole TLBC cache when it changes. Each entry also records the
generation it was read in, and a lookup drops an entry from another generation, so an
entry that missed the clear is still not used.

Programs that start their threads early and keep them rarely change the counter. A
program that keeps creating threads clears the cache each time.

Python 3.13t is free-threaded but does not expose the TLBC offset fields
Chronon needs. In that case, Chronon falls back to shared-bytecode
offset computation and does not enable TLBC caching.

---

## Zero-copy frames

A cache hit could still be slow if it copied the frame data.
If 45 frames of a 50-frame stack come from the cache, that would mean duplicating
45 frame structs just to return them to the collector.

On the [unchanged-top path](#unchanged-top-fast-path), Chronon avoids the copy. The
sample gets the freshly read top frame and a reference to a shared list of its
callers. The first such sample may copy the slot once to create that list; later
ones only increment its reference count.

When the top has changed, the new frames replace the returned ones in the slot, if
the stack still fits. The next change would make a shared list out of date, so
creating one would cost more than it saves. The sample gets its own copy of the
cached callers (`FrameInfo` structs) instead. The strings inside them are still
shared by reference count.

---

## Putting it all together

Cached callers bypass the code-object and location caches because they are
already parsed. Fresh frames still use both caches.

Chronon tracks hit rates for all caches and reports them at the end of profiling with
`--show-stats`. The frame cache reports hits, partial hits, miss causes, frames
served from cache, evictions, refused stores, and overflows. The code object cache
reports hits, misses, and generation invalidations. The TLBC cache reports hits,
misses, invalidations, and stale removals.

In that report, frame cache `hits` counts samples in which no cached frame had
returned, even if new calls were added on top. `partial_hits` counts samples in which
one or more cached frames had returned but the rest could be reused.

Hit rates are high when threads spend most of their time in stable call stacks. A low
rate means that most of the stack changes between two samples, for example because the
program makes many very short calls.

## See also

- [Sampling Python](sampling-python.md)
- [Process Lifecycle](process-lifecycle.md)
- [Binary Profile Format](binary-format.md)
- [Guide: Profiling Modes](../guide/concepts.md#profiling-modes-and-thread-state)
- [Guide: CLI Reference](../guide/cli-reference.md)
