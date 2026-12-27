---
description: "Every command and option of chronon run, dump, and replay, with defaults, limits, exit codes, and environment variables."
---

# CLI Reference

This page lists every command and option of the `chronon` command line, with defaults,
limits, and conflicts. It also covers output files, exit codes, and environment
variables. If you are new to Chronon, start with the [Tutorial](tutorial.md). For
recipes, see the [How-To Guides](how-to.md). For the ideas behind the options, see
[Concepts](concepts.md).


## Commands

Chronon provides three subcommands:

| Command | Purpose |
|---------|---------|
| [`run`](#chronon-run) | Profile a process and generate output |
| [`dump`](#chronon-dump) | Print the current stacks of a process or core file once, with source context |
| [`replay`](#chronon-replay) | Convert a binary profile to another output format |


## Common options

`chronon` and each subcommand accept these options:

| Option | Description |
|--------|-------------|
| `--help`, `-h` | Display help. `--help` gives the full text and `-h` a summary |
| `--version`, `-V` | Display the Chronon version |

`chronon help <COMMAND>` displays the same text as `chronon <COMMAND> --help`.
Subcommands accept any unambiguous prefix, such as `chronon rep`.

### Value syntax

| Placeholder | Accepted values |
|-------------|-----------------|
| `<DURATION>` | A number with the suffix `ns`, `us`, `ms`, `s`, `m`, or `h`, such as `250ms` or `1.5m`. A bare number is in seconds for `--duration` and in milliseconds for all other options. Only `--duration` accepts `0` |
| `<BOOL>` | `true` or `false` |
| `<N>`, `<FRAMES>` | An integer, at least 1 unless the entry says otherwise |


---


## `chronon run` { .chr-code }

Attach to a running process, or start a command under Chronon, and write a profile.

```
chronon run [OPTIONS] [-- COMMAND...]
chronon run --pid <PID> [OPTIONS]
```

### Target selection

One of these is required:

| Option | Description |
|--------|-------------|
| `--pid <PID>`, `-p <PID>` | Attach to a running process by PID |
| `-- COMMAND...` | Launch a command and profile it |

Chronon is flexible, but still insists you pick an actual target.


### Sampling options

| Option | Default | Description |
|--------|---------|-------------|
| `--rate <RATE>`, `-r <RATE>` | `100` | Samples per second for each captured thread. Accepts plain numbers, decimals, and the suffixes `k`, `m`, `hz`, and `khz`: `100`, `12.3k`, `1m`. `0` or `max` samples as fast as possible. Otherwise the minimum is 1 Hz. Pyroscope output accepts at most `1m`, and neither `0` nor `max`. With `--perf`, Chronon warns about a rate above `kernel.perf_event_max_sample_rate` and samples at that limit |
| `--duration <DURATION>`, `-d <DURATION>` | `0` | How long to profile. `0` means until the target exits or you press Ctrl+C. At the end, Chronon detaches from a process selected with `--pid`. It gives a command that it started a moment to exit, then kills it with `SIGKILL` |
| `--mode <MODE>` | `wall` | Which samples to keep: see [Modes](#modes) |
| `--blocking` | off | Suspend threads during each sample for consistent stacks. The pauses add up with the rate, so start with `--rate 1k`. See [Blocking vs non-blocking sampling](concepts.md#blocking-vs-non-blocking-sampling) |
| `--syscalls` | off | Linux only. Add the syscall in which a thread is blocked as the leaf frame of its stack. Conflicts with `--mode cpu`, `--gecko-skip-idle`, and `--perf`. See [Blocked syscalls](#blocked-syscalls) |

#### Modes

| Mode | Keeps |
|------|-------|
| `wall` | All samples, without a check of CPU state |
| `cpu` | Samples of threads that run on a CPU or, on Linux, wait in a run queue |
| `gil` | Samples of threads that hold the GIL |
| `all` | All samples, with the full state of each thread: GIL, CPU, idle, and garbage collection |
| `exception` | Samples of threads with an active exception. Requires Python 3.15 or later |

`--native-only` rejects `gil` and `exception`. For Gecko output, omit `--mode` or use
`--mode wall`, because Chronon records the full thread state for that format itself.
With `--perf`, omit `--mode`. To choose a mode, see
[Concepts: Profiling modes](concepts.md#profiling-modes-and-thread-state).

#### Blocked syscalls

With `--syscalls`, Chronon reads `/proc/<pid>/task/<tid>/syscall` immediately after each
stack capture and adds a synthetic frame that names the syscall. It resolves file
descriptors through `/proc/<tid>/fd` and, when permissions allow, reads path arguments
from `/proc/<pid>/mem`. If it cannot decode the arguments, it still adds the syscall
name.

These lookups are not atomic with the syscall snapshot. If the target replaces a
descriptor or path during the capture, the displayed resource can be wrong. The target
and Chronon must use the same Linux syscall ABI.

Firefox Profiler shows the syscall beneath the captured stack.
A flamegraph with its root at the bottom shows it as the top band.


### Stack options

By default, Chronon records only the Python stacks of the main interpreter. The options
in this section add native frames, change which Python frames appear, or select the perf
sampler. [Option compatibility](#option-compatibility) shows which of them work
together.

#### Native stacks

`--native` and `--native-only` conflict with each other. For the behavior and trade-offs
of hybrid stacks, see
[How to capture hybrid Python + native stacks](how-to.md#how-to-capture-hybrid-python-native-stacks).

| Option | Default | Description |
|--------|---------|-------------|
| `--native` | off | Capture hybrid stacks: Python frames together with native (C/C++/Rust) frames |
| `--native-only` | off | Capture only native stacks, without Python detection. Works for any binary |
| `--native-all-threads` | off | Sample all OS threads, including those without Python frames. Requires `--native`. `--native-only` always samples them |
| `--show-python-runtime` | off | Show the internal frames of libpython, such as the eval loop and the object allocator, which hybrid stacks hide by default. Requires `--native` or `--perf`. `--native-only` always shows them |
| `--native-symbols <LEVEL>` | `full` | Detail of native symbols: see [Symbol levels](#symbol-levels). Requires `--native` or `--native-only` |
| `--with-gsym` | off | Linux only. Generate missing GSYM files in the background, and imply `--native-symbols full`. Chronon reads existing GSYM files even without this option. Requires `--native`, `--native-only`, or `--perf` |
| `--native-stack-size <BYTES>` | `131072`, or `65528` with `--perf` | Maximum size of the native stack copy, in bytes. The limit is 16 MiB, or 65,528 bytes with `--perf`. Requires `--native`, `--native-only`, or `--perf` |
| `--native-max-frames <FRAMES>` | `1024` | Maximum number of native frames to unwind before Chronon truncates the stack. Requires `--native` or `--native-only` |

#### Symbol levels

| Level | Reads | Shows |
|-------|-------|-------|
| `dynsym` | Exported ELF dynamic symbols (`.dynsym`), without debug files | Exported function names |
| `functions` | On Linux, ELF `.symtab`, or `.dynsym` if there is none. Never DWARF | All available function names |
| `full` | Symbols and debug information | Function names, source lines, and inline frames |

On macOS, `dynsym` and `functions` are the same: both read the Mach-O symbol table of
the binary, or the dyld shared cache for system libraries, and never debug information.
A frame without a symbol appears as a module and an offset, such as `<app+0x118a>`. With
`full`, a function in a stripped binary can instead get a generated name, such as
`fun_1160`.

#### Python frames

All options in this table conflict with `--native-only` and `--perf`.

| Option | Default | Description |
|--------|---------|-------------|
| `--subinterpreters` | off | Include all Python interpreters in the process: see [Subinterpreters](#subinterpreters) |
| `--no-gc` | off | Exclude garbage collection frames |
| `--opcodes` | off | Add a synthetic frame for the current bytecode opcode of each Python frame. Works best with `--format stackcollapse` |
| `--show-importlib` | off | Show the raw importlib bootstrap frames, such as `_find_and_load_unlocked`, instead of one synthetic `<import foo.bar>` frame. Use it to debug the import machinery itself. See [How to find slow imports](how-to.md#how-to-find-slow-imports) |
| `--no-cache` | off | Disable the Python frame cache, to compare cached and uncached stacks. The cache works on Python 3.15 and patched 3.12, so the option changes nothing on 3.13 and 3.14 |

#### Subinterpreters

`chronon run` samples interpreter ID 0 unless you add `--subinterpreters`.
With the option, `<interpreter N>` markers identify the Python frames of each interpreter.
Nested interpreter calls on one OS thread produce one stack, which counts as one sample.
In wall mode, threads that sleep remain visible after they release the GIL.

The option controls only Python frames. With `--native --native-all-threads`, threads of
excluded interpreters can still appear as native stacks. See
[How to profile subinterpreters](how-to.md#how-to-profile-subinterpreters) for a
complete example.

#### Perf mode

| Option | Default | Description |
|--------|---------|-------------|
| `--perf` | off | Linux 6.0 or newer only. Sample with kernel perf events instead of Chronon's own sampler. Records Python, native, and kernel frames in one trace |
| `--kernel <BOOL>` | `true` | Linux only. Capture kernel stacks. Requires `--perf` |

Perf mode samples CPU time, so threads that sleep or block do not appear.
All output formats work, and binary output also works with `chronon replay`.
Add `--subprocesses` to include child processes in the same trace.

Python frames need perf support in the target.
Chronon sets `PYTHONPERFSUPPORT=1` for a command that it starts.
With `--pid`, the target must already run with `-X perf` or `PYTHONPERFSUPPORT=1`.
Otherwise, Chronon warns and records the perf stacks that it can resolve.
When it attaches, Chronon stops the target briefly while it opens the events.

Perf mode depends on kernel permissions:

- If the kernel refuses only kernel stacks, Chronon warns and records user-space stacks.
  `--kernel false` selects user-space stacks from the start.
- If the kernel refuses perf mode altogether, lower `kernel.perf_event_paranoid` to 2, or to
  1 for kernel stacks, or grant `CAP_PERFMON`.
  An unprivileged run can also exceed the perf memory-lock budget. In that case, lower
  `--native-stack-size` or raise `kernel.perf_event_mlock_kb`.

See [Sampling with `--perf`: Kernel frames](../internals/perf-mode.md#kernel-frames) for
what each `perf_event_paranoid` level allows.

#### Option compatibility

Chronon can capture stacks in four ways: Python stacks (the default), hybrid stacks
(`--native`), native stacks (`--native-only`), and perf mode (`--perf`). Options that
are not in this table work with all of them. "Always on" means that the capture behaves
as if the option were set.

| Option | Python | Hybrid | Native only | Perf |
|--------|:---:|:---:|:---:|:---:|
| `--mode` | yes | yes | `wall`, `cpu`, `all` | no |
| `--blocking`, `--syscalls` | yes | yes | yes | no |
| `--subinterpreters`, `--no-gc`, `--no-cache`, `--opcodes`, `--show-importlib` | yes | yes | no | no |
| `--native-all-threads` | no | yes | always on | no |
| `--show-python-runtime` | no | yes | always on | yes |
| `--native-symbols`, `--native-max-frames` | no | yes | yes | no |
| `--native-stack-size`, `--with-gsym` | no | yes | yes | yes |
| `--kernel` | no | no | no | yes |
| `--otel-context` | yes | yes | no | no |
| `--merge`, `--merge-downsample`, `--poll-interval`, `--startup-timeout` | yes | yes | yes | no |
| `--control`, `--control-mode` | yes | yes | yes | no |


### Output options

Choose the format first, because some formats restrict `--rate` and `--mode`. See
[Concepts: Output formats](concepts.md#output-formats) for what each one shows and when
to use it.

| Option | Default | Description |
|--------|---------|-------------|
| `--format <FORMAT>`, `-f <FORMAT>` | `flamegraph` | `flamegraph`, `binary`, `gecko`, `speedscope`, `chrometrace`, `stackcollapse`, `pprof`, or `pyroscope`. Repeat the option once to combine one local format with `pyroscope` |
| `--output <FILE>`, `-o <FILE>` | by format | Output file path. See [Output file names](#output-file-names) |
| `--full-filenames` | off | Show full file paths instead of basenames, for example to tell apart files with the same name in different packages |
| `--binary-compression <BOOL>` | `true` | Compress the profile with zstd. Requires `--format binary` |
| `--gecko-skip-idle` | off | Omit the stack samples of idle threads, but keep the thread-state markers. Requires `--format gecko`. Conflicts with `--syscalls` |
| `--label <KEY=VALUE>` | none | Attach a label to the profile. Repeat for several |
| `--label-from-env <[LABEL=]ENV_VAR>` | none | Attach a label with a value from the target's environment. `RANK` names the label after the variable, and `rank=SLURM_PROCID` renames it. Unset variables are skipped. Repeat for several |

#### Output file names

Without `--output`, `chronon run` and `chronon replay` write to the current directory:

| Format | Default file |
|--------|--------------|
| `flamegraph` | `profile.svg` |
| `binary` | `profile.bin` |
| `gecko` | `profile.gecko.json` |
| `speedscope` | `profile.speedscope.json` |
| `chrometrace` | `profile.chrometrace.json` (a Perfetto protobuf trace) |
| `stackcollapse` | `profile.folded` |
| `pprof` | `profile.pb.gz` |
| `pyroscope` | None. Chronon streams to a server |

Chronon replaces an existing file but does not create a missing parent directory.

Some options write more files, with names that come from the output path:

| Output | Example |
|--------|---------|
| [Profile of a child process](how-to.md#output-file-naming), with its PID | `profile.45678.svg` |
| [Snapshot](how-to.md#snapshot-file-naming), with a sequence number | `profile.001.svg` |
| Snapshot of a child process, without `--merge` | `profile.001.45678.svg` |
| Binary profile of each process with `--subprocesses --merge`, kept after the merge | In the directory `<output>.chronon.d/` |

#### Thread names

On Linux, the `binary`, `gecko`, `speedscope`, and `chrometrace` formats store the OS
name of each thread, and replay and merge preserve it. Firefox Profiler, Speedscope, and
Perfetto display the names. See
[How to identify threads by name](how-to.md#how-to-identify-threads-by-name).

#### Pyroscope options

These options have no effect without `--format pyroscope`, except that `--otel-context`
is then an error. See
[How to send profiles to Pyroscope](how-to.md#how-to-send-profiles-to-pyroscope) for
server setup, authentication, and a capture example.

| Option | Default | Description |
|--------|---------|-------------|
| `--pyroscope-base-url <URL>` | <code>http://<wbr>127.0.0.1:4040</code> | Server base URL. Chronon appends the push path |
| `--pyroscope-tenant-id <TENANT>` | none | Set the `X-Scope-OrgID` tenant header |
| `--pyroscope-basic-auth <USER:PASSWORD>` | none | Use HTTP basic authentication. Conflicts with `--pyroscope-bearer-token` |
| `--pyroscope-bearer-token <TOKEN>` | none | Use bearer-token authentication. Conflicts with `--pyroscope-basic-auth` |
| `--pyroscope-header <KEY=VALUE>` | none | Add an HTTP header. Repeat for several |
| `--pyroscope-service-name <NAME>` | target process name | Set the `service_name` label |
| `--pyroscope-label <KEY=VALUE>` | none | Add a static label. Repeat for several |
| `--pyroscope-label-from-env <[LABEL=]ENV_VAR>` | none | Add a label with a value from the target's environment. Unlike `--label-from-env`, an unset variable stops the run. Repeat for several |
| `--otel-context` | off | Add `trace_id` and `span_id` labels to the samples. Requires `-f pyroscope`, and Linux on x86-64 or AArch64 with glibc or musl. Conflicts with `--native-only` and `--perf` |
| `--pyroscope-upload-interval <DURATION>` | `10s` | Length of each pprof upload window |
| `--pyroscope-upload-timeout <DURATION>` | `10s` | Timeout of each HTTP upload |
| `--pyroscope-max-retries <N>` | `3` | Upload retries for each window. `0` is allowed |
| `--pyroscope-queue-size <N>` | `6` | Maximum number of upload windows in the queue. When the queue is full, Chronon drops the oldest |

Command-line secrets appear in process listings. To avoid that, set
`CHRONON_PYROSCOPE_BASIC_AUTH` or `CHRONON_PYROSCOPE_BEARER_TOKEN` in the
[environment](#environment-variables) instead.

`--otel-context` reads the span that each Python thread publishes, so the application
must already publish shared OpenTelemetry context. Chronon does not install
instrumentation or export traces. The labels go only to the Pyroscope stream, even when
the run also writes a local profile. See
[How to link Pyroscope profiles to OpenTelemetry spans](how-to.md#how-to-link-pyroscope-profiles-to-opentelemetry-spans)
for application requirements and Grafana configuration.


### Capture metadata

Chronon collects the capture timestamp, host, user, PID, and command line, and adds the
labels from `--label` and `--label-from-env`. The user is the owner of the *target*
process, also in elevated and cross-user captures. If Chronon cannot resolve the owner,
it leaves the user unset. A repeated label key keeps its last value, and
`--label-from-env` overrides `--label`.

The output format determines what the profile retains:

| Format | Retains |
|--------|---------|
| `binary` | All metadata and labels, plus a `chronon.sample_interval_ns` label that Chronon adds |
| `gecko`, `speedscope`, `chrometrace` | The metadata and labels. Gecko stores them in `meta`, Speedscope in its file metadata, and Perfetto in annotations |
| `flamegraph` | The user, host, and command line, in the subtitle |
| `pyroscope` | The user and host, as labels. For labels of your own, use `--pyroscope-label` and `--pyroscope-label-from-env` instead of `--label` and `--label-from-env` |
| `pprof` | No process IDs, thread IDs, status flags, or labels |
| `stackcollapse` | Only stacks and counts |

If a later analysis needs the full context, keep a binary file. `chronon replay` and
`chronon replay --merge` preserve its metadata, and `chronon replay` prints it in the
profile header. The Python API exposes it as `Profile.host`, `.user`, `.command_line`,
`.labels`, `.processes`, and `.profiler_version`.

Labels are stored per process, so a merge keeps the labels of each capture. See
[How to label profiles and tell captures apart](how-to.md#how-to-label-profiles-and-tell-captures-apart)
for examples.


### Subprocess options

For child-process discovery and examples, see
[How to profile subprocesses](how-to.md#how-to-profile-subprocesses).

| Option | Default | Description |
|--------|---------|-------------|
| `--subprocesses` | off | Profile the whole process tree below the target, including Python processes started through other launchers. Only Python processes are profiled unless you add `--native-only`. Writes one output per child, except with `--perf`, which puts all samples in one output. Without `--perf`, at most 100 child profilers run at a time |
| `--merge` | off | Merge the process tree into one profile. Requires `--subprocesses` and one format: `binary`, `gecko`, `speedscope`, `chrometrace`, or `pprof`. Conflicts with `--perf` |
| `--merge-downsample <N>` | off | Keep every Nth logical sample per process in the merged output. Requires `--merge` |
| `--poll-interval <DURATION>` | `500ms` | Time between scans for new child processes. Conflicts with `--perf` |
| `--startup-timeout <DURATION>` | `500ms` | How long to wait until the target's Python runtime can be found. A child process gets three times this value, and at least 1.5 seconds. Conflicts with `--perf` |
| `--startup-method <METHOD>` | none | Accepted for compatibility and ignored. Startup always polls for the Python runtime |


### Control channel options

The control channel lets another process send commands to a profiling session while it
runs. See
[How to use the control channel](how-to.md#how-to-use-the-control-channel-for-runtime-commands)
for recipes and [Concepts: Runtime control channel](concepts.md#runtime-control-channel)
for when to use it.

| Option | Default | Description |
|--------|---------|-------------|
| `--control <SPEC>` | off | Create the channel: `fifo:<path>` or `unix:<path>`. A path without a prefix creates a FIFO. Chronon replaces a FIFO or socket at that path, stops with an error if another file is there, and removes the channel at the end. Conflicts with `--perf` |
| `--control-mode <MODE>` | `0644` for a FIFO and `0777` for a socket, less the umask | Permissions of the channel in octal, from `0000` to `0777`, such as `0660`. The umask does not apply to them. Requires `--control` |

| Transport | Behavior |
|-----------|----------|
| `fifo:<path>` | A named pipe. Chronon executes each command but sends no response |
| `unix:<path>` | A Unix domain socket. Chronon answers each command with one line: `ok <command> [detail]` or `err <command> <message>` |

Both transports accept these commands:

| Command | Description |
|---------|-------------|
| `snapshot` | Write the data collected so far to a [numbered file](#output-file-names) and continue. Not available if `pyroscope` is the only format |
| `disable` | Pause sample collection. The session stays open, but Chronon takes no samples |
| `enable` | Resume sample collection after `disable` |
| `stop` | Stop profiling gracefully |

With `--subprocesses`, `snapshot`, `enable`, and `disable` also apply to the child
profilers, and `stop` shuts all of them down. A child profiler that attaches during a
pause starts with collection disabled. With `--merge`, `snapshot` produces one merged
file. Replies include `+N subprocess` for the child profilers that acknowledged the
command, and an `incomplete` detail if any of them was unreachable.


### Diagnostic options

| Option | Default | Description |
|--------|---------|-------------|
| `--show-stats` | off | Write detailed error statistics to stderr after the run. With `--subprocesses`, they cover only the root process |
| `--stats-format <FORMAT>` | `text` | Format of `--show-stats`: `text`, or `json` for programs |
| `--quiet`, `-q` | off | Print only warnings and errors: no status lines, subprocess messages, or final summary. Overrides `--show-stats`, and also applies to child profilers |

In scripts and CI, combine `--quiet` with `-o` so that the output path is known.

In the statistics, frame-pointer fallback counters report successful recovery steps, so
they do not indicate failed samples. Their reason breakdown identifies missing modules
or unusable unwind metadata.


### Examples

```bash
# Profile a command and write a flamegraph to profile.svg
chronon run -- python3 pipeline.py

# Profile a pytest run
chronon run -- python3 -m pytest tests/test_parser.py

# Profile a module with arguments
chronon run -- python3 -m mypackage.etl --config pipeline.yaml

# Attach to a running process, such as a Jupyter kernel, for 60 seconds
chronon run --pid 12345 --duration 60

# Sample each thread 10,000 times per second for 30 seconds
chronon run --pid 12345 --rate 10k --duration 30

# Find CPU hotspots
chronon run --pid 12345 --mode cpu --duration 30 -o cpu.svg

# Investigate latency on a timeline in Firefox Profiler
chronon run --pid 12345 --duration 60 --format gecko -o latency.gecko.json

# Look for GIL contention in a training loop: the Gecko timeline shows GIL state
chronon run --pid 12345 --duration 60 --format gecko -o gil.gecko.json

# Name the syscalls in which threads are blocked
chronon run --pid 12345 --syscalls --duration 30 \
    --format gecko -o blocked.gecko.json

# Combine Python and native frames
chronon run --pid 12345 --native --format gecko -o profile.gecko.json

# Profile a native binary
chronon run --native-only -- /usr/bin/myapp arg1 arg2

# Profile all Python processes in a parallel job
chronon run --subprocesses -- python3 parallel_etl.py
```


---


## `chronon dump` { .chr-code }

Print the stacks of a live process or core file once.
A dump always includes all Python interpreters.

```
chronon dump <PID> [OPTIONS]
chronon dump --pid <PID> [OPTIONS]
chronon dump --core <FILE> [OPTIONS]
```

### Target selection

One of these is required:

| Option | Description |
|--------|-------------|
| `<PID>` | Process ID to dump |
| `--pid <PID>`, `-p <PID>` | The same, as an option |
| `--core <FILE>`, `-c <FILE>` | Linux only. Core file to analyze |


### Display options

#### Source and variables

| Option | Default | Description |
|--------|---------|-------------|
| `--source-context <LINES>` | `0` | Source lines to show before and after the active line, from `0` to `10`. `0` shows only the active line |
| `--no-source` | off | Do not show source code |
| `--locals[=MODE]` | off | Show the arguments and locals of function frames, and the module globals of top-level frames under `Globals:`. The mode `normal`, the default for a bare `--locals`, shows user-facing values and expands objects to their attributes. `--locals=verbose` adds dunder and slot bookkeeping. Conflicts with `--native-only` |
| `--opcodes` | off | Show the bytecode opcode of each Python frame. Conflicts with `--native-only` |
| `--syscalls` | off | Linux only. Show the syscall in which each thread is blocked, with its resources and paths when Chronon can resolve them. The limits in [Blocked syscalls](#blocked-syscalls) apply. Conflicts with `--core` |
| `--json` | off | Write JSON instead of text. See [JSON output](#json-output) |

#### Frames and capture

These options work as in [`chronon run`](#stack-options), but `--native-all-threads`
also accepts `--native-only`, and there is no perf mode.

| Option | Default | Description |
|--------|---------|-------------|
| `--blocking` | off | Suspend threads during the dump for consistent stacks |
| `--native` | off | Include native (C/C++/Rust) frames. Conflicts with `--native-only` |
| `--native-only` | off | Dump only native stacks, without Python detection. Conflicts with `--native` |
| `--native-all-threads` | off | Include all OS threads, also those without Python frames. Requires `--native` or `--native-only` |
| `--show-python-runtime` | off | Show the internal frames of libpython. Requires `--native`. `--native-only` always shows them |
| `--native-symbols <LEVEL>` | `full` | [Symbol level](#symbol-levels): `dynsym`, `functions`, or `full`. Requires `--native` or `--native-only` |
| `--with-gsym` | off | Linux only. Generate missing GSYM files in the background, and imply `--native-symbols full`. Chronon reads existing GSYM files even without this option. Requires `--native` or `--native-only` |
| `--native-stack-size <BYTES>` | `131072` | Maximum size of the native stack copy, in bytes, up to 16 MiB. Requires `--native` or `--native-only` |
| `--native-max-frames <FRAMES>` | `1024` | Maximum number of native frames to unwind before Chronon truncates the stack. Requires `--native` or `--native-only` |
| `--no-gc` | off | Exclude garbage collection frames. Conflicts with `--native-only` |
| `--show-importlib` | off | Show the raw importlib bootstrap frames instead of one `<import foo.bar>` frame. Conflicts with `--native-only` |
| `--no-cache` | off | Disable the Python frame cache. Conflicts with `--native-only` |


### Subprocess options

| Option | Default | Description |
|--------|---------|-------------|
| `--subprocesses` | off | Also dump every descendant of the process, one stack dump per process. Only Python descendants are dumped unless you add `--native` or `--native-only`. Conflicts with `--core` |

Chronon walks the process tree once, so it does not see processes that start later. The
`Subprocess dump:` summary reports the number of dumped, skipped, and failed
descendants. Skipped descendants exited or were not Python processes.

The header of each dumped descendant includes its lineage, from the immediate parent to
the requested PID:

```text
● Stack dump for PID 63207 (child 5/10 of 63202; 1/2 of 63201; …; 1/1 of 62199)
```

Here, process 63207 is the fifth of ten children of 63202, and 62199 is the requested PID.

<figure class="chr-fig">
<svg viewBox="0 0 360 240" role="img" aria-labelledby="process-tree-title process-tree-desc">
  <title id="process-tree-title">The process tree behind the header of a dump</title>
  <desc id="process-tree-desc">A process tree. At the top is 62199, the requested process, with one child: 1/1 of 62199. A dashed line leads down to 63201, which has two children. The first is 63202: 1/2 of 63201. It has ten children, and the fifth is 63207: 5/10 of 63202.</desc>
  <rect class="fig-box" x="64" y="6" width="90" height="28" rx="4"/>
  <text class="t-mono" x="109" y="24">62199</text>
  <text class="t-sm t-start" x="232" y="24">requested PID</text>
  <path class="fig-line" d="M109 34 V48"/>
  <rect class="fig-box" x="64" y="48" width="90" height="20" rx="4"/>
  <text class="t-mono t-start" x="232" y="62">1/1 of 62199</text>
  <path class="fig-line fig-line--dash" d="M109 68 V92"/>
  <rect class="fig-box" x="64" y="92" width="90" height="28" rx="4"/>
  <text class="t-mono" x="109" y="110">63201</text>
  <path class="fig-line" d="M109 120 V144 M109 132 H183 V144"/>
  <rect class="fig-box" x="64" y="144" width="90" height="28" rx="4"/>
  <text class="t-mono" x="109" y="162">63202</text>
  <rect class="fig-box fig-line--faint" x="164" y="144" width="38" height="28" rx="4"/>
  <text class="t-mono t-start" x="232" y="162">1/2 of 63201</text>
  <path class="fig-line" d="M109 172 V184 M19 184 H199 M19 184 V196 M39 184 V196 M59 184 V196 M79 184 V196 M99 184 V196 M119 184 V196 M139 184 V196 M159 184 V196 M179 184 V196 M199 184 V196"/>
  <rect class="fig-box fig-line--faint" x="12" y="196" width="14" height="20" rx="2"/>
  <rect class="fig-box fig-line--faint" x="32" y="196" width="14" height="20" rx="2"/>
  <rect class="fig-box fig-line--faint" x="52" y="196" width="14" height="20" rx="2"/>
  <rect class="fig-box fig-line--faint" x="72" y="196" width="14" height="20" rx="2"/>
  <rect class="fig-box fig-box--accent" x="92" y="196" width="14" height="20" rx="2"/>
  <rect class="fig-box fig-line--faint" x="112" y="196" width="14" height="20" rx="2"/>
  <rect class="fig-box fig-line--faint" x="132" y="196" width="14" height="20" rx="2"/>
  <rect class="fig-box fig-line--faint" x="152" y="196" width="14" height="20" rx="2"/>
  <rect class="fig-box fig-line--faint" x="172" y="196" width="14" height="20" rx="2"/>
  <rect class="fig-box fig-line--faint" x="192" y="196" width="14" height="20" rx="2"/>
  <text class="t-mono t-accent t-start" x="232" y="210">5/10 of 63202</text>
  <text class="t-mono t-accent" x="99" y="234">63207</text>
</svg>
<figcaption>Read the header from the bottom of the tree to the top. The dashed line is the <code>…</code> in it.</figcaption>
</figure>

For deep trees, Chronon shows the two nearest relationships and the root relationship.
Non-Python processes in between appear in the lineage even when their own stacks are
skipped. Chronon orders siblings by PID and keeps their subtrees together.

The requested process can itself be a non-Python process, such as a shell wrapper,
supervisor, or launcher. Chronon then prints a one-line warning and continues with its
Python descendants. With `--native` or `--native-only`, it dumps the native stacks of
that process too.


### Core file options

For core-dump setup and troubleshooting, see
[How to analyze a core dump](how-to.md#how-to-analyze-a-core-dump).

| Option | Default | Description |
|--------|---------|-------------|
| `--lib-method <METHOD>` | `auto` | How to find the shared libraries of a `--core` target. `rendezvous` reads the dynamic loader's library list. `nt-file` reads the core file's `NT_FILE` note. `auto` tries `rendezvous`, then `nt-file` |


### Output

The dump command prints to stdout.
This is a dump of a program with a busy main thread and a second thread that sleeps:

```text
● Stack dump for PID 2288444
  Command line: python orders.py

  Interpreter #0

    ◎ Thread 2288444 GIL CPU
      Frame 0  total @ /srv/app/orders.py:13:18
          > 13 |         result = sum(prices)

      Frame 1  <module> @ /srv/app/orders.py:18:1
          > 18 | total([19.99, 5.0])

    ◎ Thread 2288459 IDLE
      Frame 0  fetch @ /srv/app/orders.py:7:5
          >  7 |     time.sleep(60)
```

The innermost frame comes first, so frame 0 is where each thread is now. Each frame
gives the function, file, line, and column, followed by the source line unless you pass
`--no-source`.

The badges after the thread ID show its state:

| Badge | Meaning |
|-------|---------|
| `GIL` | The thread holds the GIL. In a free-threaded build, it is active in the interpreter |
| `CPU` | The thread runs on a CPU or, on Linux, is ready to run |
| `WAIT` | The thread waits for the GIL (Python 3.15 or patched 3.12) |
| `ERR` | The thread has an active exception (Python 3.15) |
| `IDLE` | None of the above, for example because the thread sleeps or waits for I/O |
| `???` | The state is unknown |

`--locals`, `--opcodes`, and `--syscalls` add their values to the frame or thread that
they describe.


### JSON output

`chronon dump --json` writes one JSON object per process on stdout, each on one line.
With `--subprocesses`, each descendant that Chronon can dump gets its own line.
Diagnostics go to stderr.

This is part of the record for the same program with `--locals`, formatted for reading:

```json
{
  "version": 1,
  "command_line": "python orders.py",
  "pid": 2288444,
  "complete": true,
  "python_version": "3.14.6",
  "interpreters": [{
    "interpreter_id": 0,
    "threads": [{
      "thread_id": 2288444,
      "status": ["has_gil", "on_cpu"],
      "syscall": null,
      "incomplete_reason": null,
      "native_frames_unavailable": null,
      "frames": [{
        "kind": "python",
        "function": "total",
        "file": "/srv/app/orders.py",
        "line": 13, "end_line": 13, "column": 17, "end_column": 28,
        "locals": {
          "scope": "locals",
          "variables": [
            {
              "argument": false,
              "name": "result",
              "value": {"kind": "float", "value": 24.99}
            }
          ]
        }
      }]
    }]
  }]
}
```

A new field or enum value can appear within version 1.
Removing a field or changing its meaning requires a new version.

#### Processes and threads

| Field | Description |
|-------|-------------|
| `version` | Version of the record layout, currently 1 |
| `pid` | Process ID, or null for a core file |
| `command_line`, `python_version` | Command line and Python version of the process. Null if unknown, and `python_version` is always null with `--native-only` |
| `complete` | Whether stack collection was complete. An individual Python stack can still be partial |
| `interpreters` | Groups with an `interpreter_id` and `threads`. The ID is null for a native-only group. In hybrid mode, the first group can include native threads |
| `thread_id` | OS thread ID |
| `status` | List of `has_gil`, `on_cpu`, `gil_requested`, `has_exception`, `in_gc`, and `unknown`. Empty for an idle thread. `gil_requested` needs Python 3.15 or patched 3.12, and `has_exception` needs 3.15 |
| `syscall` | Blocked syscall, with `--syscalls`. Otherwise null |
| `incomplete_reason` | Null, or a diagnostic message. Its wording can change |
| `native_frames_unavailable` | Null, `not_stopped`, or `uninterruptible_sleep` |
| `frames` | Stack frames, innermost first |

#### Frames

A frame gives source positions but no source text. Its `kind` is `python` or `native`.

| Kind | Field | Description |
|------|-------|-------------|
| `python` | `function`, `file` | Function and file name. The file is null for synthetic frames |
| `python` | `line`, `end_line`, `column`, `end_column` | Source range. Columns are zero-based UTF-8 byte offsets. Unknown positions are null |
| `python` | `opcode`, `opcode_name` | With `--opcodes`, on real frames. Null if unknown |
| `python` | `locals` | With `--locals`, on real frames |
| `native` | `function`, `module` | Function and module name. Null if unresolved |
| `native` | `pc` | Address, in hexadecimal |
| `native` | `offset`, `offset_origin` | Byte offset from the module base (`module`) or the function entry (`function`). Both are null if the base is unknown |
| `native` | `file`, `line`, `column` | Source position, or null if unknown. The column is one-based |

#### Values

The `locals` object has a `scope`, which is `locals`, `globals`, or null if unknown, and
a list of `variables`. Each variable has a `name`, an `argument` flag, and a typed
`value` with a `kind`:

| Kind | Fields |
|------|--------|
| `none` | No other fields |
| `bool`, `int` | `value` |
| `float` | `value`. The strings `nan`, `inf`, and `-inf` stand for non-finite values |
| `str` | `value` |
| `bytes` | `value`, as Latin-1 text |
| `path` | `type` and `value`, for `pathlib` paths |
| `list`, `tuple` | `items`, a list of values |
| `set` | `type` and `items`, a list of values |
| `dict` | `items`, a list of objects with `key` and `value` |
| `object` | `type`, and either `items` with the `name` and `value` of each attribute, or a hexadecimal `address` |
| `recursion` | No other fields. The value contains itself |
| `unknown` | No other fields. Chronon could not identify the value |
| `unavailable` | `reason`: `read_error`, `invalid_data`, `work_limit`, `storage_limit`, `occurrence_limit`, `scan_limit`, or `depth_limit` |

Python surrogate code points, and invalid UTF-8 in type names, become U+FFFD.

Large values are shortened. `omitted` gives the number of missing items or text units,
or `true` if the count is unknown. If the capture stops before it can confirm an
omission, `unverified` gives the reason, with the same names as for `unavailable`. For
partial names, the same fields have the prefix `name_` or `type_`.


### Examples

```bash
# Print the stacks of a running process
chronon dump 12345

# Add local variables and arguments
chronon dump --pid 12345 --locals

# Also show interpreter bookkeeping attributes (dunders, slots)
chronon dump --pid 12345 --locals=verbose

# Add native frames, then also libpython internals
chronon dump --pid 12345 --native
chronon dump --pid 12345 --native --show-python-runtime

# Omit source code, or show more of it
chronon dump --pid 12345 --no-source
chronon dump --pid 12345 --source-context 4

# Show bytecode opcodes
chronon dump --pid 12345 --opcodes

# Show where threads are blocked in the kernel
chronon dump --pid 12345 --syscalls

# Print the innermost function of each thread from JSON
chronon dump --pid 12345 --json | jq '.interpreters[].threads[].frames[0].function'

# Dump a process and its Python descendants
chronon dump --pid 12345 --subprocesses

# Dump the whole process tree, including non-Python processes
chronon dump --pid 12345 --subprocesses --native-only

# Analyze a core file, with native frames or local variables
chronon dump --core /tmp/core.12345
chronon dump --core /tmp/core.12345 --native
chronon dump --core /tmp/core.12345 --locals

# Select the library discovery method
chronon dump --core /tmp/core.12345 --lib-method nt-file
```


---


## `chronon replay` { .chr-code }

Convert a binary profile to another output format.
One capture with `chronon run --format binary` can produce several visualizations later.

```
chronon replay [OPTIONS] <INPUTS>...
```

Without `--merge`, pass one binary profile file. With `--merge`, the inputs can be
`.bin` or `.chronon` files, or directories that contain them. Chronon does not overwrite
an input file.

Replay accepts only binary format v5.
For older captures, use the Chronon version that created the file.
See [Binary format compatibility](how-to.md#binary-format-compatibility).


### Options

| Option | Default | Description |
|--------|---------|-------------|
| `--format <FORMAT>`, `-f <FORMAT>` | `flamegraph` | `flamegraph`, `binary`, `gecko`, `speedscope`, `chrometrace`, `stackcollapse`, or `pprof` |
| `--output <FILE>`, `-o <FILE>` | by format | Output file path. See [Output file names](#output-file-names) |
| `--full-filenames` | off | Show full file paths instead of basenames |
| `--binary-compression <BOOL>` | `true` | Compress the output with zstd, also after a merge. Requires `--format binary` |
| `--opcodes` | off | Add synthetic opcode frames. Requires a capture that used `--opcodes` |
| `--hide-importlib` | off | Drop importlib bootstrap frames. This has an effect only if the capture used `--show-importlib`, because a default capture already omits them |
| `--merge` | off | Merge the input profiles into one output. Requires `--format` with `binary`, `gecko`, `speedscope`, `chrometrace`, or `pprof`. For `binary`, all inputs must have exactly the same Python version, such as 3.14.6 |
| `--merge-downsample <N>` | off | Keep every Nth logical sample per process. Requires `--merge` |

!!! note "Progress and intermediate files"

    The profile goes to the output file, and progress goes to **stderr**.
    Without `--merge`, replay also prints the profile metadata to **stdout**, so
    use `-o` rather than a redirect to save collapsed stacks:
    `chronon replay profile.bin -f stackcollapse -o out.folded`.

    For `gecko` and `speedscope`, both `run` and `replay` keep temporary records in
    `<output>.spool.d.<pid>.<n>`, a directory next to the output file.
    Chronon removes it at the end.


### Examples

```bash
# Flamegraph
chronon replay profile.bin -o profile.svg

# Firefox Profiler
chronon replay profile.bin --format gecko -o profile.gecko.json

# Speedscope
chronon replay profile.bin --format speedscope -o profile.speedscope.json

# pprof
chronon replay profile.bin --format pprof -o profile.pb.gz

# Collapsed stacks with synthetic opcode frames
chronon replay profile.bin --format stackcollapse --opcodes -o profile.folded

# Merge the profiles of several processes into one binary profile
chronon replay profile.*.bin --merge --format binary -o merged.bin
```


---


## Exit codes {#exit-status}

| Status | Meaning |
|--------|---------|
| `0` | Success |
| `1` | Chronon reported an error, such as a missing process, denied access, or an option that the output format does not support |
| `2` | Invalid or conflicting options on the command line, or a failed write to stdout |
| `130` | Ctrl+C interrupted Chronon while it processed a `--perf` recording |

When `chronon run` starts a command, it returns the status of that command instead:

| Command | Status |
|---------|--------|
| Exits by itself | The status of the command |
| Is killed by signal N | `128 + N` |
| Is still running at the end of the capture, so Chronon kills it | `0` |
| Exits before sampling starts | The status of the command, or `1` if that is `0` |

With `--pid`, the status does not depend on how the target exits.


---


## Environment variables

### Symbols

These variables apply only to Linux. See
[How to set up debug symbols](how-to.md#how-to-set-up-debug-symbols).

| Variable | Default | Description |
|----------|---------|-------------|
| `DEBUGINFOD_URLS` | none | Space-separated debuginfod server URLs. Chronon asks them before it uses debug files outside `/usr/lib/debug` |
| `CHRONON_DEBUG_DIRS` | `/usr/lib/debug`, unless the build sets another | Colon-separated roots to search for GSYM files and `.build-id` debug files |
| `CHRONON_DEBUGINFOD_CACHE_DIR` | `chronon/debuginfod` in the XDG cache directory | Directory for downloaded debuginfod files |
| `CHRONON_WITH_GSYM` | off | Set to `true` to generate missing GSYM files in the background, as `--with-gsym` does, but only with `--native-symbols full`. Chronon reads existing files regardless |
| `CHRONON_GSYM_CACHE_DIR` | `chronon/gsym` in the XDG cache directory, unless the build sets another | Directory for generated GSYM files |

### Pyroscope credentials

Set only one of these variables. Command-line authentication takes precedence.

| Variable | Default | Description |
|----------|---------|-------------|
| `CHRONON_PYROSCOPE_BASIC_AUTH` | none | Credentials as `USER:PASSWORD` |
| `CHRONON_PYROSCOPE_BEARER_TOKEN` | none | Bearer token |

### Logs and terminal output

| Variable | Default | Description |
|----------|---------|-------------|
| `RUST_LOG` | `warn` | Log level: `error`, `warn`, `info`, `debug`, or `trace` |
| `CHRONON_TELEMETRY` | off | Set to `1` to log each invocation to the local syslog: command, user, options, and the start of the target command line. A successful command also logs its completion |
| `COLUMNS` | `120` | Width for local values in `chronon dump` text output, from 80 to 240. Also the width of error and warning messages, from 72 to 110 with a default of 92 |
| `NO_COLOR` | unset | Set to `1` to disable colors in text output. Error and warning messages in a terminal keep theirs |

### Memory reader

`CHRONON_MEMORY_READER` selects how Chronon reads the target's memory on Linux:

| Value | Behavior |
|-------|----------|
| `process-vm-readv` (default) | Combines many scattered reads into one `process_vm_readv` syscall. If the kernel does not have that syscall, Chronon falls back to `proc-mem` |
| `proc-mem` | Reads `/proc/<pid>/mem`, with one read per region. This can be slower |

Set `CHRONON_MEMORY_READER=proc-mem` if a forked child of the target is killed during a
capture on a machine that has almost no free hugepages. Under that pressure,
`process_vm_readv` can make the kernel take a shared page away from the child instead of
splitting the page, which can kill the child. Reads through `/proc/<pid>/mem` avoid
this.


## See also

- [Tutorial](tutorial.md)
- [How-To Guides](how-to.md)
- [Concepts](concepts.md)
