---
description: "How Chronon combines the Python stack and the native stack of a thread into one call stack."
---

# Hybrid Merging

With `--native`, Chronon reads two stacks for each sampled thread. The Python
walk follows CPython's `_PyInterpreterFrame` chain, and the native walk unwinds
the machine stack from the thread's registers. Each one is missing what the other
has, so Chronon merges them before it records the sample.

This page explains how it decides where each Python frame belongs between the
native ones, and what happens when the two stacks do not fit together. It assumes
the ideas in [Native Stack Unwinding](native-unwinding.md) and uses the same
example, [`sort.py`](native-unwinding.md): `process` calls `qsort` in the C
library, which calls the Python function `compute`.

```
main -> process -> [qsort in C] -> compute
```

Chronon captures the native state and walks the Python frames during the same
stop, with or without `--blocking`, so both stacks describe the same instant. A
merge can still fail, for example if the thread stops while CPython is updating
its frame chain. Chronon then rejects the sample instead of joining stacks that do
not agree.

## Finding the Python groups

A **group** is a run of Python calls that one activation of CPython's eval loop
handles, that is, one call of the C function `_PyEval_EvalFrameDefault` that has
not returned yet. In the example there are two: `main` and `process` belong to the first
activation, and `compute` belongs to a second one, which started when `qsort` called
back into Python:

<figure class="chr-fig chr-moves">
<svg viewBox="0 28 420 216" role="img" aria-labelledby="python-groups-title python-groups-desc">
  <title id="python-groups-title">How the Python groups start</title>
  <desc id="python-groups-desc">The stack grows upward. main and then process run inside the same eval loop. process calls qsort. When qsort calls back into Python, a second eval loop starts, and compute runs inside it.</desc>
  <rect class="fig-panel" x="4" y="136" width="300" height="100"/>
  <text class="t-mono t-start" x="18" y="190.5">eval loop</text>
  <rect class="fig-box fig-box--accent" x="124" y="190" width="168" height="36"/>
  <text class="t-mono" x="208" y="212.5">main</text>
  <g class="fig-in-1">
    <rect class="fig-box fig-box--accent" x="124" y="146" width="168" height="36"/>
    <text class="t-mono" x="208" y="168.5">process</text>
  </g>
  <g class="fig-in-2">
    <rect class="fig-panel" x="4" y="92" width="300" height="44"/>
    <text class="t-mono t-start" x="18" y="118.5">qsort</text>
  </g>
  <g class="fig-in-3">
    <rect class="fig-panel" x="4" y="36" width="300" height="56"/>
    <text class="t-mono t-start" x="18" y="68.5">eval loop</text>
    <rect class="fig-box fig-box--accent" x="124" y="46" width="168" height="36"/>
    <text class="t-mono" x="208" y="68.5">compute</text>
  </g>
  <g class="fig-in-4">
    <path class="fig-line fig-line--accent" d="M312 46 H320 V82 H312"/>
    <text class="t-accent t-start" x="330" y="68.5">group 2</text>
    <path class="fig-line fig-line--accent" d="M312 146 H320 V226 H312"/>
    <text class="t-accent t-start" x="330" y="190.5">group 1</text>
  </g>
</svg>
<figcaption>Python calls stay in one eval loop. The callback from <code>qsort</code> starts another.</figcaption>
</figure>

CPython marks the boundary itself. When native code enters the eval loop, CPython
adds an internal [entry frame](sampling-python.md#which-frames-to-include) to the
`_PyInterpreterFrame` chain. It is not a Python call, so Chronon does not show it
in the profile, but its address is valuable: the entry frame lives on the machine
stack, inside the eval loop activation that owns the group.

The `previous` pointers therefore lead from the last Python frame of each group to
the machine stack, and from there to the next group:

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 420 234" role="img" aria-labelledby="previous-pointers-title previous-pointers-desc">
  <title id="previous-pointers-title">The path of the previous pointers</title>
  <desc id="previous-pointers-desc">One path of previous pointers: from compute to the entry frame at 0x1800 on the machine stack, back to process, then main, and then to the entry frame at 0x3800.</desc>
  <text class="t-title" x="67" y="16">PYTHON FRAMES</text>
  <text class="t-title" x="326" y="16">MACHINE STACK</text>
  <rect class="fig-panel" x="240" y="28" width="172" height="76"/>
  <text class="t-mono" x="326" y="46.5">eval loop</text>
  <rect class="fig-panel" x="240" y="104" width="172" height="38"/>
  <text class="t-mono" x="326" y="127.5">qsort</text>
  <rect class="fig-panel" x="240" y="142" width="172" height="84"/>
  <text class="t-mono" x="326" y="162.5">eval loop</text>
  <rect class="fig-box fig-box--accent" x="4" y="57" width="126" height="36"/>
  <text class="t-mono" x="67" y="79.5">compute</text>
  <rect class="fig-box fig-box--accent" x="4" y="130" width="126" height="36"/>
  <text class="t-mono" x="67" y="152.5">process</text>
  <rect class="fig-box fig-box--accent" x="4" y="182" width="126" height="36"/>
  <text class="t-mono" x="67" y="204.5">main</text>
  <rect class="fig-box" x="252" y="54" width="148" height="42" rx="6"/>
  <text x="326" y="71.5">entry frame</text>
  <text class="t-mono t-off" x="326" y="88.5">0x1800</text>
  <rect class="fig-box" x="252" y="176" width="148" height="42" rx="6"/>
  <text x="326" y="193.5">entry frame</text>
  <text class="t-mono t-off" x="326" y="210.5">0x3800</text>
  <text class="t-mono" x="185" y="60">previous</text>
  <path class="fig-line fig-line--accent" d="M130 68 H250.5" marker-end="url(#arrow-accent)"/>
  <path class="fig-line fig-line--accent" d="M252 84 H185 V148 H131.5" marker-end="url(#arrow-accent)"/>
  <path class="fig-line fig-line--accent" d="M67 166 V180.5" marker-end="url(#arrow-accent)"/>
  <path class="fig-line fig-line--accent" d="M130 200 H250.5" marker-end="url(#arrow-accent)"/>
  <rect class="fig-ring fig-blink" x="4" y="57" width="126" height="36" style="--at:0"/>
  <rect class="fig-ring fig-blink" x="252" y="54" width="148" height="42" rx="6" style="--at:1.5"/>
  <rect class="fig-ring fig-blink" x="4" y="130" width="126" height="36" style="--at:3"/>
  <rect class="fig-ring fig-blink" x="4" y="182" width="126" height="36" style="--at:4.5"/>
  <rect class="fig-ring fig-blink" x="252" y="176" width="148" height="42" rx="6" style="--at:6"/>
</svg>
<figcaption>One chain of pointers. At the end of each group it passes through an entry frame, inside the eval loop.</figcaption>
</figure>

The entry frame comes last in its group, so Chronon marks the first real frame of
the group as pending and fills in the address when it reaches the entry frame. The
address is stored on that frame, so the two stay together when the
[frame cache](profiling-fast.md#the-frame-cache) reuses all or part of a stack.

The Python walk can also contain entries that Chronon adds itself. An
`<import name>` marker is not a group and stays next to the Python group that
follows it. A `<GC>` marker is dropped, because the native stack already shows the
collector running.

## Matching groups to native activations

The native walk records a stack pointer (SP) for each raw native frame. For the
same sample, it could return this stack. Most frames are left out, and the names
are only for the reader, because the merge uses nothing but addresses:

```
_PyEval_EvalFrameDefault  SP 0x1000
qsort                     SP 0x2000
_PyEval_EvalFrameDefault  SP 0x3000
Py_RunMain                SP 0x4000
```

The stack grows toward lower addresses, so each activation owns the memory from
its own stack pointer up to its caller's. An entry frame belongs to the activation
whose interval contains it:

```
activation_sp <= entry_address < caller_sp
```

With entry frames at the shortened addresses `0x1800` and `0x3800`, the first maps
to the activation at `0x1000`, which runs `compute`, and the second to the one at
`0x3000`, which runs `process` and `main`.

Three rules cover the irregular cases. Frames with equal stack pointers are part of
one physical activation, and the last of them owns the interval. Zero stack
pointers are ignored. A decrease in stack pointers makes the mapping invalid.

Chronon then builds the merged stack:

1. It removes each matched eval loop activation and records its position as the
   place to insert the Python group.
2. It removes the remaining CPython runtime frames, unless
   `--show-python-runtime` is set.
3. It resolves symbols for the native frames that are left, and inserts each group
   at its recorded position.

For the example, the result is `compute`, `qsort`, `process`, `main`, from the
innermost frame out:

<figure class="chr-fig">
<svg viewBox="0 0 420 246" role="img" aria-labelledby="merge-title merge-desc">
  <title id="merge-title">Matching Python groups to native activations</title>
  <desc id="merge-desc">Three native activations on a stack-pointer axis. Entry address 0x1800 of the group compute falls in the eval loop activation from 0x1000 to 0x2000. Entry address 0x3800 of the group process and main falls in the eval loop activation from 0x3000 to 0x4000. The merged stack is compute, qsort, process, main.</desc>
  <text class="t-title" x="62" y="20">PYTHON</text>
  <text class="t-title" x="239" y="20">NATIVE</text>
  <text class="t-title" x="364" y="20">MERGED</text>
  <rect class="fig-panel" x="190" y="44" width="98" height="64"/>
  <text class="t-mono" x="239" y="80.5">eval loop</text>
  <text class="t-mono t-end" x="182" y="48.5">0x1000</text>
  <rect class="fig-panel" x="190" y="108" width="98" height="64"/>
  <text class="t-mono" x="239" y="144.5">qsort</text>
  <text class="t-mono t-end" x="182" y="112.5">0x2000</text>
  <rect class="fig-panel" x="190" y="172" width="98" height="64"/>
  <text class="t-mono" x="239" y="208.5">eval loop</text>
  <text class="t-mono t-end" x="182" y="176.5">0x3000</text>
  <text class="t-mono t-end" x="182" y="240.5">0x4000</text>
  <rect class="fig-box fig-box--accent" x="4" y="52" width="116" height="48"/>
  <text class="t-mono" x="62" y="72">compute</text>
  <text class="t-mono" x="62" y="90">0x1800</text>
  <path class="fig-line fig-line--accent" d="M120 76 H188.5" marker-end="url(#arrow-accent)"/>
  <rect class="fig-box fig-box--accent" x="4" y="180" width="116" height="48"/>
  <text class="t-mono" x="62" y="200">process, main</text>
  <text class="t-mono" x="62" y="218">0x3800</text>
  <path class="fig-line fig-line--accent" d="M120 204 H188.5" marker-end="url(#arrow-accent)"/>
  <rect class="fig-panel" x="316" y="108" width="96" height="64"/>
  <text class="t-mono" x="364" y="144.5">qsort</text>
  <rect class="fig-box fig-box--accent" x="316" y="44" width="96" height="64"/>
  <text class="t-mono" x="364" y="80.5">compute</text>
  <rect class="fig-box fig-box--accent" x="316" y="172" width="96" height="32"/>
  <text class="t-mono" x="364" y="192.5">process</text>
  <rect class="fig-box fig-box--accent" x="316" y="204" width="96" height="32"/>
  <text class="t-mono" x="364" y="224.5">main</text>
  <path class="fig-line" d="M288 76 H314.5" marker-end="url(#arrow)"/>
  <path class="fig-line" d="M288 140 H314.5" marker-end="url(#arrow)"/>
  <path class="fig-line" d="M288 204 H314.5" marker-end="url(#arrow)"/>
</svg>
<figcaption>Each entry address falls inside one eval loop, and the Python group takes its place.</figcaption>
</figure>

Because the match comes before symbol resolution, it does not depend on names.
Compiler suffixes such as `.cold`, for the rarely executed part of a function, and
changes to CPython's eval loop symbols cannot break it. It does not need frame
pointers either, since DWARF and compact unwind information also give the stack
pointer of each frame.

Inlined functions do not disturb the result. One raw frame can expand into several
symbolized ones, but each keeps the index of its raw frame, so a Python group is
still inserted once, at that boundary.

## Truncation and failed merges

The two stacks do not always fit. What Chronon does depends on the cause:

| Situation | Result |
|-----------|--------|
| The native walk ended early, for example at the frame limit | Groups that map are merged. The rest follow a `<truncated tail>` marker |
| The stack copy was too small for the unwinder | A live sample is rejected. Increase `--native-stack-size` |
| A Python group has no completed entry address (`MissingEntryFrame`) | The merge fails |
| An address fits no interval of a complete native stack (`UnmappedEntryFrame`) | The merge fails |

When a merge fails, `chronon run` drops that thread and any threads after it in the
same sampling pass, and the unwinder API returns an error. A core file offers no later
sample to retry, so Chronon keeps the Python-only stack there.

`--show-stats` lists merge failures separately from native unwind failures, such as
`Frame limit reached` and `Stack copy too small`.

## See also

- [Sampling Python](sampling-python.md)
- [Native stack unwinding](native-unwinding.md)
- [Modules and symbols](modules-and-symbols.md)
- [Blocking vs non-blocking](blocking-mode.md)
