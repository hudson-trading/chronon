# Rust documentation audit

This audit covers every Rust source file in `hudson-trading/main` at
`6955477ae56b0b3722cbc054c9bb09d6066fe5dc`.

## Symbol coverage

| Reviewed source | Count |
| --- | ---: |
| Rust files | 403 |
| Syntax declarations | 13,537 |
| Macro-generated declarations | 719 |
| All declarations | 14,256 |
| Functions and methods | 6,200 |
| Enums | 231 |
| Struct and variant fields | 3,845 |

The symbol ledger has one row for every Rust item, field, enum variant, and
function declaration. It includes tests, benches, build scripts, nested
functions, foreign items, anonymous constants, tuple fields, and code behind
inactive `cfg` branches. Local bindings and `use` imports are not documentation
targets. Two re-export-only files have no declarations, but the file manifest
still covers them.

| Documentation decision | Count |
| --- | ---: |
| `documented` | 3,231 |
| `not-needed` | 10,127 |
| `not-applicable` | 898 |

`documented` means rustdoc is present. `not-needed` means a comment would only
repeat the name, type, or immediate context. `not-applicable` covers declarations
such as `impl` blocks and item macro calls.

Every function body also has a decision:

| Function-body decision | Count |
| --- | ---: |
| `explained-by-comments` | 1,187 |
| `no-comment-needed` | 4,945 |
| `declaration-only` | 68 |

Internal comments explain an invariant, ordering rule, format detail, safety
condition, algorithm, or a test phase. They do not narrate plain control flow.

The audit follows macros. All 23 local `macro_rules!` definitions are in the
manifest. Fifteen create items and eight do not. Each item created by a local
macro has its own ledger row. This includes the 23 helpers created by
`time_phase!` and declarations passed as macro arguments. The `bitflags!` and
`thread_local!` inputs add eight more rows. Derive output is not included. An
external procedural macro creates that code, so there is no source location
where a comment can be maintained.

## Comment coverage

The current-comment ledger covers all comments, not only rustdoc.

| Current comments | Count |
| --- | ---: |
| Comment blocks | 6,229 |
| Comment tokens | 11,959 |
| Tokens inside function bodies | 3,455 |
| Rust files | 403 |

Each current block has a truth, relevance, and style review. Its location and
text hashes bind the review to the source. A source edit makes the check fail
until the block is reviewed again.

The preservation ledger starts from every comment on the pinned `main` commit.

| Original-comment result | Count |
| --- | ---: |
| Original blocks checked | 4,771 |
| Original tokens checked | 9,684 |
| Restored exactly | 3,138 |
| Retained exactly | 1,494 |
| Rewritten with recorded evidence | 139 |

An exact match must keep the same code-token gap, inline placement, order, and
unbroken text. Eight adjacent original blocks map to merged current blocks. The
checker verifies each member and its order. Rewritten blocks have a reason in
the ledger. There is no deletion disposition.

This protects short but useful comments such as benchmark labels, `Warmup`,
wire-layout notes, and `GIVEN`, `WHEN`, and `THEN` markers. These comments must
not disappear only because they are short.

## Review method

The first review split the tree into three disjoint scopes. A later cross-review
checked 1,754 added or rewritten blocks from a different scope and corrected
112 concrete problems. Of those, 21 were in the root and Python scope. The
other 91 were in the formats, native, process, suspend, unwind, perf, bench, and
test scopes. A separate growth review checked another 286 blocks. Checks also
covered repeated comments, inline comments, moved comments, reordered comments,
and merged blocks.

The style review used the [official ASD-STE100 FAQ](https://www.asd-ste100.org/STE_faq.html)
for short sentences, one topic at a time, active voice, and stable words. It
used [Wikipedia's signs of AI writing](https://en.wikipedia.org/wiki/Wikipedia:Signs_of_AI_writing)
as a defect checklist, not as an authorship detector. Technical terms remain
where simpler words would make the comment less exact.

## Reproducible check

Run this command from the repository root:

```console
python3 scripts/check_rust_documentation.py
```

The command runs 17 adversarial regression tests and then checks:

1. all 747,100 baseline Rust code tokens;
2. all 14,256 declaration rows and all 6,200 body decisions;
3. all 6,229 current comment blocks;
4. all 4,771 original comment blocks;
5. source-file hashes, ledger hashes, unique row IDs, and checked review states.

The only code-token differences are six trailing commas that rustfmt requires
after newly documented multiline record variants. The check names each comma.
All other Rust code tokens match the pinned commit.

The syntax audit covers macOS source, but this Linux worktree cannot run a full
macOS build. Comments on `VmMapping` now state the external-mutation assumption.
The existing `mach_vm_remap(copy = 0)` design cannot enforce that assumption.
