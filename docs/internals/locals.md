---
description: "How chronon dump --locals reads local variables from another process, and how its output marks missing or shortened values."
---

# Local Variable Inspection

`chronon dump --locals` shows the local variables of each Python frame. A frame holds
only pointers, so for each variable Chronon must follow pointers through memory that
may be changing, very large, or cyclic, and still finish quickly with a readable
result.

It does this in two steps. **Capture** reads the target and copies a limited part of
each value into Chronon's own memory. **Formatting** turns that copy into text and
never touches the target. Most of this page is about the limits on capture, and about
how the output shows that something was left out. The
[design note](../locals-renderer-design-note.md) explains why the steps are separate.

Neither step runs Python code in the target: no methods, no getters, and no
`__repr__`. `--locals=verbose` raises the limits. For command examples, see
[Inspect local variables](../guide/how-to.md#how-to-inspect-local-variables).

## Acquisition and display

This function has variables that are too long, too deep, or cyclic to show in full:

```python
def ship(order, *, express=False):
    note = "x" * 400
    parts = list(range(40))
    nested = [[[[1]]]]
    loop = [1]
    loop.append(loop)
    time.sleep(60)
```

With `COLUMNS=80`, `chronon dump --locals` shows this for its frame (`parts` is joined
on one line here):

```text
Arguments:
  order: {"id": 17, "items": [["bolt", 4], ["nut", 8]]}
  express: True

Locals:
  note: "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"...(+352)
  parts: [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, ...(+24)]
  nested: [[[[...]]]]
  loop: [1, <recursion>]
```

`...(+24)` says that 24 items are missing. `nested` ends where the depth limit stopped
the capture, and `loop` contains itself.
[Missing data and display markers](#missing-data-and-display-markers) lists every
marker.

Because the copy is complete before formatting starts, Chronon can format a value
after the target exits, and changing the terminal width or color never causes another
read. Two captures of the same variable can still differ, because the target may run
between them.

The main components are:

| Component | Responsibility |
| --- | --- |
| [Frame reader](https://github.com/hudson-trading/chronon/blob/main/crates/chronon-python-engine/src/objects/locals/mod.rs) | Select local slots or namespace entries and capture each variable. |
| [Value readers](https://github.com/hudson-trading/chronon/blob/main/crates/chronon-python-engine/src/objects/locals/values/mod.rs) | Decode supported Python layouts and return typed facts. |
| [Capture builder](https://github.com/hudson-trading/chronon/blob/main/crates/chronon-python-engine/src/objects/capture/builder.rs) | Build one bounded occurrence table for each variable. |
| [Owned data](https://github.com/hudson-trading/chronon/blob/main/crates/chronon-python-engine/src/objects/preview.rs) | Store values, child indexes, and incomplete-data status. |
| [Value formatter](https://github.com/hudson-trading/chronon/blob/main/src/cli/value_render/render.rs) | Select display syntax, escapes, and line layout. |
| [Variable sections](https://github.com/hudson-trading/chronon/blob/main/src/cli/commands/dump_locals/value_format.rs) | Place variables in argument, local, or global sections. |

## Owned values

Each `Variable` owns a name, an argument flag, and a `CapturedValue`.
A `CapturedValue` contains a root index and a flat vector of `ValueEntry` records.
Each record contains a container with child indexes or a **scalar**, which is a value
without children, such as a number or a string.
A child item represents one value, one attribute, or one dictionary key/value pair.

Child indexes always point to later records. A captured value therefore cannot contain a
cycle, and the formatter can walk it without remembering which records it has visited.

An object can appear in a value more than once. Each appearance, called an
**occurrence**, has its own record, because one can be cut by the depth limit where
another is not. Behind them, Chronon reads the object only once for each variable. It
remembers what that read established: the scalar data, or the first children and whether
there are more. A failed read is remembered too, so a second occurrence does not try it
again. A cut made for one occurrence is not remembered as a fact about the object.

## Capture order

Capture works breadth-first, one layer at a time, so that a small budget still shows the
outer shape of a value. For `[[1, 2], [3, 4]]`, Chronon records the outer list, then
both inner lists, and only then the numbers. Within a layer, the parents take turns: the
first round admits `1` and `3`, and the second admits `2` and `4`. If the budget runs
out halfway, both inner lists have shown something.

<figure class="chr-fig chr-moves">
<svg viewBox="0 0 360 260" role="img" aria-labelledby="budget-title budget-desc">
  <title id="budget-title">A budget of five values, spent layer by layer</title>
  <desc id="budget-desc">The value is a list that contains the lists 1, 2 and 3, 4. A budget of five values pays for the outer list, then for both inner lists, and then for the numbers 1 and 3. Nothing is left for the numbers 2 and 4.</desc>
  <text class="t-start" x="136" y="18.5">budget</text>
  <circle class="fig-dot fig-dot--quiet" cx="198" cy="14" r="7"/>
  <circle class="fig-dot fig-out-3" cx="198" cy="14" r="7"/>
  <circle class="fig-dot fig-dot--quiet" cx="222" cy="14" r="7"/>
  <circle class="fig-dot fig-out-3" cx="222" cy="14" r="7"/>
  <circle class="fig-dot fig-dot--quiet" cx="246" cy="14" r="7"/>
  <circle class="fig-dot fig-out-2" cx="246" cy="14" r="7"/>
  <circle class="fig-dot fig-dot--quiet" cx="270" cy="14" r="7"/>
  <circle class="fig-dot fig-out-2" cx="270" cy="14" r="7"/>
  <circle class="fig-dot fig-dot--quiet" cx="294" cy="14" r="7"/>
  <circle class="fig-dot fig-out-1" cx="294" cy="14" r="7"/>
  <path class="fig-line" d="M180 84 V108 M95 132 V108 H265 V132"/>
  <path class="fig-line" d="M95 170 V194 M61 218 V194 H129 V218"/>
  <path class="fig-line" d="M265 170 V194 M231 218 V194 H299 V218"/>
  <rect class="fig-box" x="110" y="46" width="140" height="38" rx="5"/>
  <rect class="fig-box fig-box--accent fig-in-1" x="110" y="46" width="140" height="38" rx="5"/>
  <text class="t-mono" x="180" y="69.5">[[1, 2], [3, 4]]</text>
  <rect class="fig-box" x="45" y="132" width="100" height="38" rx="5"/>
  <rect class="fig-box fig-box--accent fig-in-2" x="45" y="132" width="100" height="38" rx="5"/>
  <text class="t-mono" x="95" y="155.5">[1, 2]</text>
  <rect class="fig-box" x="215" y="132" width="100" height="38" rx="5"/>
  <rect class="fig-box fig-box--accent fig-in-2" x="215" y="132" width="100" height="38" rx="5"/>
  <text class="t-mono" x="265" y="155.5">[3, 4]</text>
  <rect class="fig-box" x="35" y="218" width="52" height="38" rx="5"/>
  <rect class="fig-box fig-box--accent fig-in-3" x="35" y="218" width="52" height="38" rx="5"/>
  <text class="t-mono" x="61" y="241.5">1</text>
  <rect class="fig-box" x="205" y="218" width="52" height="38" rx="5"/>
  <rect class="fig-box fig-box--accent fig-in-3" x="205" y="218" width="52" height="38" rx="5"/>
  <text class="t-mono" x="231" y="241.5">3</text>
  <g class="fig-out-4">
    <rect class="fig-box" x="103" y="218" width="52" height="38" rx="5"/>
    <text class="t-mono" x="129" y="241.5">2</text>
  </g>
  <g class="fig-in-4">
    <rect class="fig-box fig-box--muted" x="103" y="218" width="52" height="38" rx="5"/>
    <text class="t-mono t-off" x="129" y="241.5">2</text>
  </g>
  <g class="fig-out-4">
    <rect class="fig-box" x="273" y="218" width="52" height="38" rx="5"/>
    <text class="t-mono" x="299" y="241.5">4</text>
  </g>
  <g class="fig-in-4">
    <rect class="fig-box fig-box--muted" x="273" y="218" width="52" height="38" rx="5"/>
    <text class="t-mono t-off" x="299" y="241.5">4</text>
  </g>
</svg>
<figcaption>Each value costs one. Both inner lists get a turn before the budget runs out.</figcaption>
</figure>

A parent leaves the rounds when it has no more children, or when the budget refuses one.

Before it opens a value, the builder checks whether the same address is already an
ancestor. If so, the value contains itself and is shown as recursion. The same address
elsewhere in the value is an alias, which is not a cycle and is shown again, within the
limits. In the figure, `part` is `[1]` and `pair` is `[part, part]`:

<figure class="chr-fig">
<svg viewBox="0 0 420 212" role="img" aria-labelledby="cycle-and-alias-title cycle-and-alias-desc">
  <title id="cycle-and-alias-title">A cycle and an alias</title>
  <desc id="cycle-and-alias-desc">The second item of the list loop points back to loop itself, and Chronon shows it as recursion. Both items of the list pair point to the same list, part, and Chronon shows its contents twice.</desc>
  <text class="t-mono" x="85" y="18">loop</text>
  <rect class="fig-box" x="35" y="28" width="100" height="40" rx="5"/>
  <path class="fig-line" d="M85 28 V68"/>
  <text class="t-mono" x="60" y="52.5">1</text>
  <circle class="fig-dot" cx="110" cy="48" r="4"/>
  <path class="fig-line fig-line--accent" d="M110 48 V88 a8 8 0 0 1 -8 8 H18 a8 8 0 0 1 -8 -8 V56 a8 8 0 0 1 8 -8 H34" marker-end="url(#arrow-accent)"/>
  <text class="t-mono" x="315" y="18">pair</text>
  <rect class="fig-box" x="265" y="28" width="100" height="40" rx="5"/>
  <path class="fig-line" d="M315 28 V68"/>
  <circle class="fig-dot" cx="290" cy="48" r="4"/>
  <circle class="fig-dot" cx="340" cy="48" r="4"/>
  <path class="fig-line fig-line--accent" d="M290 48 V109" marker-end="url(#arrow-accent)"/>
  <path class="fig-line fig-line--accent" d="M340 48 V109" marker-end="url(#arrow-accent)"/>
  <rect class="fig-box" x="275" y="110" width="80" height="40" rx="5"/>
  <text class="t-mono" x="315" y="134.5">1</text>
  <text class="t-mono t-start" x="366" y="134.5">part</text>
  <text class="t-sm" x="85" y="184">shown as</text>
  <text class="t-mono" x="85" y="204">[1, &lt;recursion&gt;]</text>
  <text class="t-sm" x="315" y="184">shown as</text>
  <text class="t-mono" x="315" y="204">[[1], [1]]</text>
</svg>
<figcaption><code>loop</code> leads back to itself. <code>pair</code> only reaches <code>part</code> twice, so Chronon shows it twice.</figcaption>
</figure>

A dictionary entry is admitted as a pair and counts as two occurrences. The builder
never shows a key without its value.

The turns decide only the order in which children enter the result. Chronon reads the
children of a parent before that parent takes its first turn, and this can take many
reads. An early parent can therefore use up the work or storage budget before a later
parent gets a child. Nothing guarantees equal shares between branches, variables, frames,
or threads.

At the depth limit, the builder does not read a container's children. It marks the
container as cut by depth, which is different from empty. If another occurrence of the same
object was already read, its known facts are used without another read.

## Budgets and limits

[CaptureBudget](https://github.com/hudson-trading/chronon/blob/main/crates/chronon-python-engine/src/objects/capture/budget.rs)
tracks three quantities:

- Work: one unit for each byte that Chronon asks to read, and for each step of
  scanning a container or adding a child to the result.
- Storage: the bytes of buffers, records, caches, and scalar contents.
- Occurrences: the records in the result, one for each appearance of an object.

The limits are nested: every charge counts against the value, its frame, and the whole
dump, which covers all captured threads and interpreters. One huge value therefore cannot
use up the whole frame's allowance, and a new value or frame gets at most what is left of
the outer allowance. Failed reads and discarded allocations are not refunded.

Storage is counted conservatively. When a container grows, the full size of the new
buffer is charged. A string that several occurrences share is charged for each of them,
which also bounds how much text the formatter can produce. The counters are not
a measurement of process memory or time.

The current default resource limits are:

| Scope | Normal work / storage | Verbose work / storage | Normal / verbose occurrences |
| --- | --- | --- | --- |
| One value | 33,554,432 units / 32 MiB | 134,217,728 units / 128 MiB | 16,384 / 131,072 |
| One frame | 67,108,864 units / 64 MiB | 536,870,912 units / 512 MiB | 262,144 / 2,097,152 |
| Whole dump | 67,108,864 units / 64 MiB | 536,870,912 units / 512 MiB | 262,144 / 2,097,152 |

The frame limit currently equals the dump limit, so the first frames can use what later
frames would have needed. A limit is a ceiling and reserves nothing.

[ValuePolicy](https://github.com/hudson-trading/chronon/blob/main/crates/chronon-python-engine/src/objects/locals/values/mod.rs)
also limits data shape:

| Limit | Normal | Verbose |
| --- | ---: | ---: |
| Scalar code points or bytes | 256 | 1,048,576 |
| Name code points | 96 | 65,536 |
| Container items | 16 | 16,384 |
| Visible object attributes | 10 | 16,384 |
| Attribute candidates | 40 | 65,536 |
| Depth limit, with root at zero | 3 | 3 |
| Namespace entries | 16,384 | 65,536 |
| Namespace candidates | 65,536 | 262,144 |

A frame of a module or class body has a namespace instead of local slots. In normal mode,
its values use smaller limits: 160 characters or bytes, eight items, four attributes, 16
attribute candidates, and depth two. Verbose mode uses the same limits everywhere.
Normal mode also hides names such as `__name__` in namespaces and object attributes.

Chronon reads fewer children than these limits allow if fewer occurrences are left in the
budget. After the last child it keeps, it looks one step further to learn whether the
container ends there. If that read fails, the value is marked as incomplete even though
every stored child is correct. Hidden and deleted entries are not shown, but looking at
them still counts as work.

## Missing data and display markers

`MissingData` records what the capture established:

| State | Meaning |
| --- | --- |
| `None` | The relevant source ended successfully. |
| `Count(n)` | Exactly `n` source units are absent. |
| `Unknown` | More data exists, but its count is unknown. |
| `Unverified(reason)` | The reader could not establish complete coverage. |

The reasons are a failed read, invalid data, and the work, storage, occurrence, scan, and
depth limits. An exact count from a container's header does not hide a failed check of
its end. When the formatter shortens a value further, it adds to the count and keeps an
`Unverified` state.

The output shows these markers:

| Marker | Meaning |
| --- | --- |
| `...(+24)` | 24 characters, bytes, items, or entries are missing. Large counts are abbreviated, as in `...(+4.9k)`. |
| `...` | Something is missing, and the count is unknown or does not fit. |
| `<?>` | The value could not be read. |
| `<recursion>` | The value contains itself. |
| `...: locals incomplete`, `...: globals incomplete` | The list of variables is incomplete. |

Several reasons can share one marker; the captured data keeps the exact reason. If the
formatter reaches its own limit, the dump says so in a separate notice.

## Python data and frame rules

A function keeps its local variables in numbered slots in the frame. Module and class
bodies keep theirs in a dictionary. The code object's `co_flags` tell Chronon which one
to read. Of the slots, it reads at most 1,024. The first ones are the arguments:
positional, keyword-only, `*args`, and `**kwargs`. An empty slot is a variable without a
value and is not shown. Hidden slots and unsupported slot kinds are not shown either. If
the name of a slot cannot be read, the variable appears as `local_N` and is marked as
incomplete.

[Cell setup](https://github.com/hudson-trading/chronon/blob/main/crates/chronon-python-engine/src/objects/locals/cell_setup.rs)
handles variables that a nested function shares. CPython stores such a variable in a cell
object, and Chronon shows the value inside the cell. The function creates its cells in
its first instructions (`MAKE_CELL` and `COPY_FREE_VARS`), so a slot can still hold the
plain argument if the capture comes earlier. That argument can itself be a cell object,
which must be shown as it is.

Chronon therefore compares the instruction position with these first instructions, on
CPython 3.13 to 3.15, and opens a cell only if it was certainly created. If the position
is ambiguous, the value is unavailable. On free-threaded builds, the position is relative
to the [bytecode copy](sampling-python.md#thread-local-bytecode-caches-tlbc) that the
thread runs.

The
[thread reader](https://github.com/hudson-trading/chronon/blob/main/crates/chronon-unwind/src/python/locals.rs)
walks the frames a second time to read their variables. It applies the same rules as the
[stack walk](sampling-python.md#which-frames-to-include), so each result belongs to the
right frame even if a frame is skipped or a display filter hides one. The walk stops
after 4,096 frame records. Frames without a result are marked as incomplete.

For an object, Chronon shows the attributes that are stored in it, from its instance
dictionary and its `__slots__`. Properties and other computed attributes need code to run,
so they are not shown, and their absence is not reported as missing data. If a class defines
a property with the same name as a stored attribute, the property wins in Python, so
Chronon leaves out the stored value. To find such cases it looks through at
most 64 classes in the method resolution order and 512 class attributes. If the classes
cannot be read completely, the object is marked as incomplete.

For a class, Chronon shows the names defined in that class and leaves out inherited ones.
If normal mode hides names such as `__module__`, a `...` marks the place.
Built-in objects without an instance dictionary appear as their type and address.

Within the size limits, scalars are captured without loss. A string keeps its Python code
points, including lone surrogates, bytes stay bytes, and a float keeps its IEEE-754 bits.
Quotes and escapes are added once, by the formatter. A value of an unsupported type
appears as its type and address, or as unavailable.

The
[path reader](https://github.com/hudson-trading/chronon/blob/main/crates/chronon-python-engine/src/objects/locals/values/paths.rs)
rebuilds the text of a `pathlib` path. It uses the cached `_str` attribute if the path
has one. Otherwise it joins the raw segments, and only if it could read all of them,
because one missing segment can change the root of the path. Windows drives with
non-ASCII letters need matching Unicode tables for case conversion. The formatter uses
the separators of the captured path type.

## Pure display and source text

The output is 120 columns wide. The `COLUMNS` environment variable changes that, within
80 to 240. The formatter tries to put a value on one line and breaks it over several
lines, or shortens it, if it does not fit.

Formatting has a limit of its own, for the whole dump, in verbose mode too. The work
and the bytes it may produce are each limited to
`128 * capture_storage_limit + 2048 * capture_occurrence_limit`. Attempts that do not fit
also count. Space for color codes is counted even when color is off, so color
does not change what is shown.

[SourceProvider](https://github.com/hudson-trading/chronon/blob/main/src/cli/source.rs)
reads the source lines shown next to each frame. It also finishes before formatting
starts, and it is limited to 1 MiB per file, 1,024 files, and 8 MiB in total, including
the paths and an index of line positions.

If a file is cut by a limit, Chronon keeps its complete lines. If it contains invalid
UTF-8, Chronon keeps the lines before the first invalid one. The source text in the
output has a separate limit of 8 MiB.

## See also

- [How to inspect local variables](../guide/how-to.md#how-to-inspect-local-variables)
- [CLI Reference: display options of `chronon dump`](../guide/cli-reference.md#display-options)
- [Locals Renderer Design Note](../locals-renderer-design-note.md)
- [Core Dump Analysis](core-dumps.md)
