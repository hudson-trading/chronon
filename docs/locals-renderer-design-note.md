---
description: "Why chronon dump --locals captures values first and formats them afterwards."
---

# Locals Renderer Design Note

This note explains why `chronon dump --locals` captures values first and formats them later. The feature shows local values from live processes and core files without executing target code. A frame gives Chronon pointers instead of values, so the problem is to turn raw `PyObject*` pointers from remote memory into readable output, even when that memory is partial, stale, recursive, or huge. [Local variable inspection](internals/locals.md) describes the current implementation and its limits.

The data path starts with frame locals extraction. For each Python frame, except markers such as `<GC>` that Chronon adds to the stack itself, it reads local names from `co_localsplusnames` on the code object and slot pointers from `localsplus` on the frame. That gives `name -> pointer` bindings. The slot index shows which names are arguments. Module and class frames keep their variables in a namespace dictionary, so Chronon reads that dictionary instead.

The core design choice is to split the work into two phases, capture and formatting.

The capture phase walks from a root pointer and builds a bounded table of owned values. Each record is a scalar or a container whose children are other records in the table. Every appearance of an object gets its own record. This phase enforces limits on depth, on items per container, on the number of records, and on the memory and work it can use. If it reaches a limit or a remote read fails, it marks the value as incomplete and stops expanding that branch.

The formatting phase turns that table into Python-like text. It cannot read target memory. It decides layout, escapes, and truncation (`...`), and it shows recursion markers (`<recursion>`) that the capture recorded. The same captured value always produces the same text for a given width and color setting.

A single recursive pass would mix structural exploration with string assembly, and that behaves badly under a limited budget or bad memory. One deep early branch can consume the whole budget before its siblings are read. A read failure in the middle of formatting leaves partial output to repair. Shared and cyclic objects need extra bookkeeping inside the formatter.

Capture is breadth-first because useful summaries under a tight budget need the outer shape of a container first. Breadth-first order reads the top-level items before it expands any of them. Depth-first order can spend the budget inside the first item before it reaches the others.

The split also keeps CPython layout handling away from presentation. The layouts of dictionaries, sets, and strings depend on the Python version, and that code stays in the capture modules. Each phase can be tested and changed on its own. The cost is that capture must decide what to copy without knowing how much of it will fit on the line, so it can read values that the formatter then truncates.

Capture treats remote memory as untrusted. Reads are bounded, and address arithmetic is checked for overflow. Container scans skip deleted entries. Unknown types appear as their type name and address. When something fails, the result is bounded partial output.

For the exact limits and the markers in the output, see [Local Variable Inspection](internals/locals.md). To use the feature, see [How to inspect local variables](guide/how-to.md#how-to-inspect-local-variables).
