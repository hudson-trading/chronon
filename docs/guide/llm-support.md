---
description: "Let a coding agent find hot frames and call paths in a Chronon profile with chronon-query and its agent skill."
---

# LLM Support

Ask a coding agent where your program spends its time, and get an answer that cites
sample counts from a real profile. Chronon supplies two parts for this:

- `chronon-query` is a command-line tool that answers questions about a binary profile
  in JSON, with limits on rows and output size.
- `chronon-query-profile` is an optional skill that teaches the agent to find hot frames
  (the ones with the most samples), inspect call paths, and support each conclusion with
  query results.


## Install the query tool

Use [uv](https://docs.astral.sh/uv/getting-started/installation/) to install
both `chronon` and `chronon-query` for your agent.

```bash
uv tool install chronon-profiler
```

The [installation guide](https://github.com/hudson-trading/chronon#installation)
also covers prebuilt archives and Cargo. If your release lacks `chronon-query`,
[build from source](https://github.com/hudson-trading/chronon#build-from-source).
If you installed the old standalone crate with Cargo, run
`cargo uninstall chronon-query` before you install `chronon-profiler` with Cargo.

Check that both commands report the same version:

```bash
chronon --version
chronon-query --version
```

To install only the query tool from a source checkout, run
`cargo install --locked --path . --no-default-features --features query`.


## Install the agent skill

The agent skill is optional. It is one Markdown file:
[download `SKILL.md`](https://github.com/hudson-trading/chronon/blob/main/skills/chronon-query-profile/SKILL.md)
or use the copy in a checkout of the Chronon source.

From the checkout, copy it into your agent's personal skill directory:

=== "Codex"

    ```bash
    mkdir -p "$HOME/.agents/skills/chronon-query-profile"
    cp skills/chronon-query-profile/SKILL.md \
      "$HOME/.agents/skills/chronon-query-profile/SKILL.md"
    ```

=== "Claude Code"

    ```bash
    mkdir -p "$HOME/.claude/skills/chronon-query-profile"
    cp skills/chronon-query-profile/SKILL.md \
      "$HOME/.claude/skills/chronon-query-profile/SKILL.md"
    ```

Then start a new agent session, and make sure that `chronon-query --help` works in the
agent's shell.

The skill is now available in all your local projects.
To update it from a newer checkout, copy the file again.

??? note "Install the skill for one project only"

    Create the parent directory in your project, then copy the same `SKILL.md` file to this path:

    | Agent | Path from the project root |
    |-------|----------------------------|
    | Codex | `.agents/skills/chronon-query-profile/SKILL.md` |
    | Claude Code | `.claude/skills/chronon-query-profile/SKILL.md` |

    See the
    [Codex skill locations](https://learn.chatgpt.com/docs/build-skills#where-codex-loads-local-skills)
    and [Claude Code skill locations](https://code.claude.com/docs/en/skills#where-skills-live)
    for discovery rules.


## Capture a profile

If you already have a binary profile, go to the
[next section](#ask-the-agent-to-analyze-the-profile). Otherwise, save this program as
`query_demo.py`. It does arithmetic for three seconds, then hashes values for three
seconds:

```python
--8<-- "docs/guide/examples/query_demo.py"
```

Capture both phases in one binary profile:

```bash
chronon run --mode all --format binary -o profile.bin -- python3 query_demo.py
```

At the default rate of 100 samples per second, the six-second run records about 600 samples.

The query tool reads Chronon binary files with Python, native, or perf frames, and it
also reads merged profiles. It requires format v5. See
[Binary format compatibility](how-to.md#binary-format-compatibility) for older files.

!!! warning "Capture with the command line"

    Use files from `chronon run`. The Python function `profile_process()` stores the frames
    of each stack in the opposite order, so `chronon-query` swaps self time with the
    outermost caller and `callers` with `callees`.
    See [Frames and their ordering](../python-api/concepts.md#frames-and-their-ordering).


## Ask the agent to analyze the profile

Start your agent in the directory that contains `profile.bin`, and name the skill in
your request:

=== "Codex"

    ```text
    Use $chronon-query-profile to analyze profile.bin.
    Find the main hotspots and compare 1s..2s with 4s..5s.
    Include the sample counts, percentages, and commands that support each finding.
    ```

=== "Claude Code"

    ```text
    /chronon-query-profile Analyze profile.bin.
    Find the main hotspots and compare 1s..2s with 4s..5s.
    Include the sample counts, percentages, and commands that support each finding.
    ```

You know what this program does, so you can check the answer. It must place `arithmetic`
in the first range and `hash_values` in the second, and connect each to frame IDs,
sample counts, and call paths.

For your own capture, change the filename and time ranges.
If you do not know the ranges yet, ask the agent to find the phases first.

The skill starts with a summary, selects a relevant thread, and inspects hot frames and
their callers. To keep the conversation small, it leaves raw profiles and SQLite indexes
on disk and runs each profile query with `--budget 8000`, a limit in bytes. If the
summary is over that budget, the skill retries once with `--budget 16000`. If the retry
is also too large, the agent reports the limit instead of a diagnosis.

## Find hot frames and call paths

The following sections run the same kind of queries by hand on `profile.bin`.
Start with a summary:

```bash
chronon-query summary profile.bin --pretty
```

The response includes sample counts, process and thread IDs, and hot frames.
Its `next_actions` field suggests queries to try next.

### Rank the frames

Use `top` to rank frames by self or cumulative sample count:

```bash
chronon-query top profile.bin --sort self-time --limit 10 --pretty
chronon-query top profile.bin --sort cumulative --limit 10 --pretty
```

| Count | Includes a frame when | A high count means |
|-------|-----------------------|--------------------|
| Self | It is the leaf, or innermost frame | The work is inside that frame |
| Cumulative (default) | It is anywhere in the stack, once per sample | The work is in that frame or in functions that it calls |

These counts estimate where time goes. They cannot tell you how long one call took, or
how many calls there were.

Each row contains a frame, its sample count, and its percentage of the samples in the
selected scope. This is the first self-time row for the example, without its `file`,
`kind`, and `label` fields:

```json
{
  "frame": {"id": "f4", "function": "hash_values", "line": 17},
  "percent": 48.83,
  "rank": 1,
  "samples": 293
}
```

Line 17 of `hash_values` was the leaf frame in 293 of 600 samples, or almost half of the
run. Each source line of a function is a separate frame, so one function can occupy
several rows. A capture with `--opcodes` also splits a line by opcode.

### Follow a frame

The `id` value `f4` is a frame handle, which selects that frame in later queries.
Handles, counts, and percentages vary between captures, so replace `f4` with a handle
from your own output:

```bash
chronon-query callers profile.bin --frame f4 --limit 10 --pretty
chronon-query callees profile.bin --frame f4 --limit 10 --pretty
chronon-query stacks profile.bin --contains f4 --limit 5 --pretty
```

`callers` shows the frames that call it directly, and `callees` the frames that it
calls. `stacks` shows the call paths that contain it. Each returned stack has its own
handle, such as `s3`, which selects a single call path:

```bash
chronon-query stacks profile.bin --stack s3 --limit 1 --pretty
```

A handle belongs to the index of one profile. Do not reuse it for a different profile.

Query output lists stack frames from root to leaf. A stack handle identifies the
complete captured stack, but the response is a preview with up to 12 root frames and 12
leaf frames. With `--contains`, the preview also includes the selected frame if it lies
between those ends. `--stack` has the same preview limit. Check `frames_truncated` in
each row before you treat its frames as a complete call path.


## Inspect changes over time

An average over the whole run hides phases.
To find them, count samples over time and list the hot frames in each window:

```bash
chronon-query timeline profile.bin --bucket 500ms --limit 20 --pretty
chronon-query windows profile.bin --bucket 1s --top 3 --limit 10 --pretty
```

In the example, the hot frames change from `arithmetic` to `hash_values` after about
three seconds. Profile time includes interpreter startup, so the exact transition varies
between captures.

<figure class="chr-fig">
<svg viewBox="0 0 360 174" role="img" aria-labelledby="hot-by-second-title hot-by-second-desc">
  <title id="hot-by-second-title">The hot function in each second and in the whole run</title>
  <desc id="hot-by-second-desc">Six columns, one for each second. The first three are all arithmetic, and the last three all hash_values. A seventh column, the whole run, is half of each.</desc>
  <text class="t-title t-start" x="10" y="16">EACH SECOND</text>
  <text class="t-title t-end" x="350" y="16">WHOLE RUN</text>
  <text class="t-mono" x="76" y="38">arithmetic</text>
  <text class="t-mono t-accent" x="214" y="38">hash_values</text>
  <rect class="fig-dot fig-dot--quiet" x="10" y="48" width="40" height="100" rx="2"/>
  <rect class="fig-dot fig-dot--quiet" x="56" y="48" width="40" height="100" rx="2"/>
  <rect class="fig-dot fig-dot--quiet" x="102" y="48" width="40" height="100" rx="2"/>
  <rect class="fig-dot" x="148" y="48" width="40" height="100" rx="2"/>
  <rect class="fig-dot" x="194" y="48" width="40" height="100" rx="2"/>
  <rect class="fig-dot" x="240" y="48" width="40" height="100" rx="2"/>
  <rect class="fig-dot fig-dot--quiet" x="300" y="48" width="50" height="50"/>
  <rect class="fig-dot" x="300" y="98" width="50" height="50"/>
  <text class="t-sm t-start" x="10" y="167">0s</text>
  <text class="t-sm t-end" x="280" y="167">6s</text>
  <text x="325" y="167">mixed</text>
</svg>
<figcaption>The whole run looks like an even mix, but no second does.</figcaption>
</figure>

When you know the interesting ranges, restrict a query to one of them, or compare two:

```bash
chronon-query top profile.bin --sort self-time --from 1s --to 2s --pretty
chronon-query diff profile.bin --a 1s..2s --b 4s..5s --limit 10 --pretty
```

`diff` compares cumulative frame counts and their percentage of samples in each range.
Its row for line 17 of `hash_values` contains these values:

```json
{
  "a_percent": 0.0,
  "a_samples": 0,
  "b_percent": 97.0,
  "b_samples": 97,
  "delta_percent_points": 97.0,
  "delta_samples": 97
}
```

Times are relative to the start of the profile, unlike `Sample.timestamp_us` in the
Python API, which uses the Unix epoch. The suffixes are `us`, `ms`, and `s`, with
decimal values such as `1.5s`. Bare numbers mean microseconds. A range includes its
start and excludes its end.

### Select a thread or process

To select a thread, use its ID from the summary:

```bash
chronon-query top profile.bin --thread 12345 --from 1s --to 2s --pretty
```

In a merged profile, `--thread` alone matches that thread ID in all processes.
Add `--process` to select the thread of one process:

```bash
chronon-query top merged.bin --process 12000 --thread 12345 --pretty
```

`--process` requires `--thread`.


## Index files and SQL

The first query creates a SQLite index in `profile.bin.chrononq/index.sqlite`, next to
the capture, and later queries reuse it. The directory of the profile must therefore be
writable when the tool creates or replaces the index. A change in source size, source
modification time, or index schema causes a rebuild.

You can also create or rebuild the index explicitly:

```bash
chronon-query index profile.bin
chronon-query index profile.bin --force
```

Everything in the index comes from the profile, so you can delete the `.chrononq` directory.
The next query builds it again.

If the standard commands cannot answer a question, use `sql` for a bounded, read-only
`SELECT` or `WITH` query:

```bash
chronon-query sql profile.bin \
  'SELECT frame_id, function, file, line FROM frame ORDER BY frame_id' \
  --max-rows 10 --max-bytes 10000 --pretty
```

| Table | Contents |
|-------|----------|
| `frame` | The frames |
| `stack_frame` | The order of frames in each stack |
| `sample_run` | Runs of repeated samples, with `sample_count` as their weight |

A row count from `sample_run` is not a sample count, so sum `sample_count` instead.
For questions about time, prefer the standard commands.
The schema can change, so check it after you upgrade Chronon.


## Commands and output limits

| Command | Purpose | Default row limit |
|---------|---------|-------------------|
| `index` | Create or rebuild the SQLite index | None |
| `manifest` | Describe commands and response fields, optionally for a profile | None |
| `summary` | Report profile metadata and initial hot frames | 20 thread streams, 8 frames per ranking |
| `top` | Rank self or cumulative frames | `20` |
| `callers`, `callees` | Inspect immediate frame relationships | `20` |
| `stacks` | Show stacks for a frame or stack handle | `10` |
| `timeline` | Count samples per bucket, default `100ms` | `200` |
| `windows` | Show hot frames per bucket, default `10s` and top `3` | `50` |
| `diff` | Compare cumulative frames across two time ranges | `20` |
| `sql` | Execute a read-only query | `50` |

Three kinds of options limit the output:

| Option | Applies to | Limits |
|--------|------------|--------|
| `--limit` | `top`, `callers`, `callees`, `stacks`, `timeline`, `windows`, `diff` | Rows. `windows` also accepts `--top` for the frames in each bucket |
| `--max-rows`, `--max-bytes` | `sql` | Rows and bytes. The default byte limit is `50000` |
| `--budget` | All commands | Bytes of JSON, without the final newline. The default is `200000` and the minimum is `18` |

If a response exceeds the budget, the tool replaces it with a smaller error response or
a minimal `{"truncated":true}` response. Use a smaller row limit or time range, or raise
the budget. `summary` has no row limit, so only the budget applies.

Check `truncated` before you interpret a result as complete. These options limit only
the output, and do not reduce the work of building an index or running SQL.

JSON is compact by default, and `--pretty` indents it.

```bash
chronon-query top profile.bin --limit 5 --budget 10000
chronon-query manifest --pretty
```


## See also

- [Binary capture and replay](how-to.md#how-to-capture-binary-profiles-for-later-analysis)
- [Python API tutorial](../python-api/tutorial.md)
- [Binary format](../internals/binary-format.md)
