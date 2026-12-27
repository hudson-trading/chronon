---
title: "Python API Reference"
description: "Signatures, defaults, return values, and exceptions of every function and class in the chronon Python package."
---

# Python API Reference

This page describes every class, function, and enumeration in the `chronon`
package: signatures, defaults, return values, and exceptions.

```python
import chronon
```

Functions live in `chronon`, and classes and enumerations live in
`chronon.types`. The installed version is `chronon.__version__`. The two
rendering helpers in `chronon.visualization` are described in
[Jupyter Integration](jupyter.md#programmatic-rendering-helpers).

If you are new to the API, start with the [Tutorial](tutorial.md).
[Concepts](concepts.md) explains how the pieces fit together, and the
[How-To Guides](how-to.md) give recipes for specific tasks.

Three terms appear throughout:

- **Target**: the process that Chronon profiles.
- **Sample**: one thread's stack and state at one moment.
- **Tick**: one sampling pass over all threads of the target. Each tick
  produces one sample per captured thread.

## Module overview

| Symbol | Kind | Summary |
|--------|------|---------|
| [`profile_process()`](#chronon.profile_process) | function | Profile a running process in the background and write a binary file. |
| [`profile_self()`](#chronon.profile_self) | function | Context manager that profiles the current process. |
| [`stream_process()`](#chronon.stream_process) | function | Stream live samples from a running process. |
| [`stream_self()`](#chronon.stream_self) | function | Stream live samples from the current process. |
| [`read_profile()`](#chronon.read_profile) | function | Load a binary profile into a `Profile` object. |
| [`open()`](#chronon.open) | function | Alias for `read_profile()`. |
| [`is_python_process()`](#chronon.is_python_process) | function | Check whether a process runs a supported Python. |
| [`SamplingMode`](#chronon.types.SamplingMode) | enum | Controls which samples to keep (all, CPU-only, GIL-only, exception). |
| [`JobState`](#chronon.types.JobState) | enum | States of a background profiling job. |
| [`ProfileProcessJob`](#chronon.types.ProfileProcessJob) | class | Handle for a background capture, which can also take snapshots with [`snapshot()`](#chronon.types.ProfileProcessJob.snapshot). |
| [`ProfileRunResult`](#chronon.types.ProfileRunResult) | class | Result of a completed profiling job. |
| [`ProcessRecordStream`](#chronon.types.ProcessRecordStream) | class | Iterator over live sampling records. |
| [`SampleRecord`](#chronon.types.SampleRecord) | class | One sampling tick from a stream. |
| [`Profile`](#chronon.types.Profile) | class | A loaded profile, iterable over `Sample` objects. |
| [`Sample`](#chronon.types.Sample) | class | One thread's stack and state in a recorded profile. |
| [`SampleIter`](#chronon.types.SampleIter) | class | Iterator over `Sample` objects, yielded by `Profile.__iter__`. |
| [`Frame`](#chronon.types.Frame) | class | One stack frame within a recorded sample. |
| [`FrameIter`](#chronon.types.FrameIter) | class | Iterator over `Frame` objects, yielded by `Sample.__iter__`. |
| [`Profiler`](#chronon.types.Profiler) | class | Takes one sampling pass each time you ask. |
| [`ThreadSnapshot`](#chronon.types.ThreadSnapshot) | class | One thread's stack and state in a live sample. |
| [`FrameSnapshot`](#chronon.types.FrameSnapshot) | class | Stack frame within a `ThreadSnapshot`. |
| [`HeatmapData`](#chronon.types.HeatmapData) | class | Per-line times, statistics, and stacks for the heatmap. |
| [`RuntimeStats`](#chronon.types.RuntimeStats) | class | Sample counts per thread-state flag. |
| [`CollapsedStack`](#chronon.types.CollapsedStack) | class | One collapsed stack entry with count. |
| [`LineOpcodeStat`](#chronon.types.LineOpcodeStat) | class | Sample count for one opcode on one line. |
| [`OpcodePosition`](#chronon.types.OpcodePosition) | class | Sample count for one column span within a `LineOpcodeStat`. |
| [`load_ipython_extension()`](#chronon.load_ipython_extension) | function | Register the `%%profile` Jupyter magic. |
| [`unload_ipython_extension()`](#chronon.unload_ipython_extension) | function | Hook for `%unload_ext chronon`. Does nothing. |

Captures cover only the main interpreter unless you pass `subinterpreters=True`.
When one interpreter calls into another on the same OS thread, Chronon records
one sample for that thread and marks each boundary with an `<interpreter N>`
frame. See [How to profile subinterpreters](how-to.md#how-to-profile-subinterpreters)
for a complete example.

---

## Functions

### `chronon.profile_process` {#chronon.profile_process}

```python
chronon.profile_process(
    pid: int,
    output_path: str | PathLike[str],
    duration_secs: float | None = 5.0,
    sample_interval_us: int = 1000,
    mode: SamplingMode = SamplingMode.All,
    native: bool = False,
    blocking: bool = False,
    opcodes: bool = False,
    compression: bool = True,
    subinterpreters: bool = False,
) -> ProfileProcessJob
```

Profile a running Python process in the background and write the samples to a
binary file.

The call attaches to the target, starts a background thread that samples it,
and returns a [`ProfileProcessJob`](#chronon.types.ProfileProcessJob).
Use the job to wait for the result, take a snapshot, or cancel. Keep a
reference to it: if the job is garbage collected, the capture stops. When your
program exits, Chronon cancels the jobs that are still running and saves their
data.

The file holds the stacks, the thread-state flags, and metadata such as the
target's Python version. Load it with
[`read_profile()`](#chronon.read_profile).

The default capture never suspends the target. With `native=True` or
`blocking=True`, Chronon stops the target's threads briefly for each sample.

#### Parameters

| Name | Type and default | Description |
|---|---|---|
| `pid` | `int`<br>*required* | Process ID of the target. |
| `output_path` | `str | PathLike[str]`<br>*required* | Path of the binary file. The parent directory must exist. |
| `duration_secs` | `float | None`<br>default `5.0` | Maximum capture time in seconds. Must be greater than zero. `None` means no limit: the capture runs until you cancel it or the target exits. |
| `sample_interval_us` | `int`<br>default `1000` | Time between ticks in microseconds. Must be greater than zero. The default asks for 1,000 ticks per second. The measured rate is usually somewhat lower. A shorter interval gives finer detail and a larger file. |
| `mode` | [`SamplingMode`](#chronon.types.SamplingMode)<br>default `SamplingMode.All` | Which samples to keep: all of them, or only those of threads that were on CPU, held the GIL, or had an active exception. |
| `native` | `bool`<br>default `False` | Capture C, C++, and Rust frames as well as Python frames, at a higher cost per sample. See [Native stack unwinding](../guide/concepts.md#native-stack-unwinding). |
| `blocking` | `bool`<br>default `False` | Stop the target's threads while Chronon reads their stacks. The stacks are then consistent, and fewer samples fail. See [Blocking mode](../internals/blocking-mode.md). |
| `opcodes` | `bool`<br>default `False` | Record the bytecode opcode and source columns of each frame, as in [`Frame.opcode`](#chronon.types.Frame). |
| `compression` | `bool`<br>default `True` | Compress the sample data with zstd. |
| `subinterpreters` | `bool`<br>default `False` | Include all Python interpreters. By default, capture only the main interpreter. |

**Returns:** [`ProfileProcessJob`](#chronon.types.ProfileProcessJob)

**Raises:**

- `ValueError` if the PID, duration, or sample interval is zero, if the PID or
  duration is negative, or if the duration is not finite.
- `OverflowError` if the sample interval is negative.
- `PermissionError` if the OS denies access to the target, or if a process on
  Linux uses `native=True` or `blocking=True` on itself.
- `RuntimeError` if the process does not exist or does not run a
  [supported Python](#chronon.is_python_process), or if the attach fails for
  another reason.

Later errors, such as an output file that Chronon cannot write, come from
[`job.wait()`](#chronon.types.ProfileProcessJob.wait).

**Example:**

```python
job = chronon.profile_process(
    pid=12345,
    output_path="profile.bin",
    duration_secs=10.0,
    mode=chronon.types.SamplingMode.CpuOnly,
)
result = job.wait(timeout=30.0)
print(f"Collected {result.sample_count} samples")
```

---

### `chronon.profile_self` {#chronon.profile_self}

```python
chronon.profile_self(
    output: str | PathLike[str],
    *,
    interval_us: int = 1000,
    mode: SamplingMode = SamplingMode.All,
    native: bool = False,
    blocking: bool = False,
    opcodes: bool = False,
    subinterpreters: bool = False,
    compression: bool = True,
    duration_secs: float | None = None,
) -> context manager[ProfileProcessJob]
```

Profile the current process for as long as a `with` block runs.

The block starts a job on entry, then cancels it and waits for it on exit. The
name after `as` is that [`ProfileProcessJob`](#chronon.types.ProfileProcessJob),
which you can use to take a snapshot, for example. After the block, the context
manager's `result` property holds the
[`ProfileRunResult`](#chronon.types.ProfileRunResult). Reading `result` earlier
raises `RuntimeError`.

Linux does not let a process ptrace its own threads, so `native=True` and
`blocking=True` raise `PermissionError` there. For those captures, call
[`profile_process()`](#chronon.profile_process) from another process.

#### Parameters

| Name | Type and default | Description |
|---|---|---|
| `output` | `str | PathLike[str]`<br>*required* | Path of the binary file. The parent directory must exist. |
| `interval_us` | `int`<br>default `1000` | Time between ticks in microseconds. |
| `mode` | [`SamplingMode`](#chronon.types.SamplingMode)<br>default `SamplingMode.All` | Which samples to keep. |
| `native` | `bool`<br>default `False` | Capture C, C++, and Rust frames. |
| `blocking` | `bool`<br>default `False` | Stop the threads while Chronon reads their stacks. |
| `opcodes` | `bool`<br>default `False` | Record the opcode and source columns of each frame. |
| `subinterpreters` | `bool`<br>default `False` | Include all Python interpreters. By default, capture only the main interpreter. |
| `compression` | `bool`<br>default `True` | Compress the sample data with zstd. |
| `duration_secs` | `float | None`<br>default `None` | Maximum capture time in seconds, even if the block runs longer. `None` means capture until the block ends. |

**Returns:** a context manager that yields a
[`ProfileProcessJob`](#chronon.types.ProfileProcessJob)

**Raises:** on entry, the same errors as
[`profile_process()`](#chronon.profile_process). On exit, the same errors as
[`ProfileProcessJob.wait()`](#chronon.types.ProfileProcessJob.wait), with a
timeout of 10 seconds, or `duration_secs` plus 5 seconds if you set it. If the
block itself raised, its exception propagates and an exit error becomes a
`RuntimeWarning`.

**Example:**

```python
session = chronon.profile_self("output.bin")
with session as job:
    sum(range(50_000_000))  # your workload

# output.bin is now ready to read
print(f"Collected {session.result.sample_count} samples")
```

---

### `chronon.stream_process` {#chronon.stream_process}

```python
chronon.stream_process(
    pid: int,
    sample_interval_us: int = 1000,
    mode: SamplingMode = SamplingMode.All,
    native: bool = False,
    blocking: bool = False,
    opcodes: bool = False,
    duration_secs: float | None = None,
    subinterpreters: bool = False,
) -> ProcessRecordStream
```

Sample a running process and receive the results as they arrive, without a file.

The returned [`ProcessRecordStream`](#chronon.types.ProcessRecordStream) yields
one [`SampleRecord`](#chronon.types.SampleRecord) per tick. It ends when the
duration expires, the target exits, or you call `close()`. A `with` block closes
it for you.

The stream buffers up to 128 records. If your code falls further behind,
sampling pauses until you read more.

#### Parameters

| Name | Type and default | Description |
|---|---|---|
| `pid` | `int`<br>*required* | Process ID of the target. |
| `sample_interval_us` | `int`<br>default `1000` | Time between ticks in microseconds. |
| `mode` | [`SamplingMode`](#chronon.types.SamplingMode)<br>default `SamplingMode.All` | Which samples to keep. |
| `native` | `bool`<br>default `False` | Capture C, C++, and Rust frames. |
| `blocking` | `bool`<br>default `False` | Stop the target's threads while Chronon reads their stacks. |
| `opcodes` | `bool`<br>default `False` | Accepted, but live frames do not expose opcodes. Use [`profile_process()`](#chronon.profile_process) to record them. |
| `duration_secs` | `float | None`<br>default `None` | Maximum streaming time in seconds. `None` means stream until the target exits or you call `close()`. |
| `subinterpreters` | `bool`<br>default `False` | Include all Python interpreters. By default, capture only the main interpreter. |

**Returns:** [`ProcessRecordStream`](#chronon.types.ProcessRecordStream)

**Raises:**

- `ValueError` if the PID, duration, or sample interval is zero, if the PID or
  duration is negative, or if the duration is not finite.
- `OverflowError` if the sample interval is negative.

The attach happens in the background, so the remaining errors come from the
loop that reads the stream:

- `PermissionError` if the OS denies access to the target, or if a process on
  Linux uses `native=True` or `blocking=True` on itself.
- `RuntimeError` if the attach fails or if 100 ticks in a row fail.

**Example:**

```python
with chronon.stream_process(pid=12345, duration_secs=5.0) as records:
    for record in records:
        for thread in record.threads:
            top = thread.frames[0].function if thread.frames else "(idle)"
            print(f"t={record.timestamp_us}  {thread.id}  {top}")
```

---

### `chronon.stream_self` {#chronon.stream_self}

```python
chronon.stream_self(
    *,
    interval_us: int = 1000,
    mode: SamplingMode = SamplingMode.All,
    native: bool = False,
    blocking: bool = False,
    opcodes: bool = False,
    subinterpreters: bool = False,
    duration_secs: float | None = None,
) -> ProcessRecordStream
```

Stream live samples from the current process. This is
[`stream_process()`](#chronon.stream_process) with `pid` set to `os.getpid()`.

On Linux, `native=True` and `blocking=True` raise `PermissionError`, as in
[`profile_self()`](#chronon.profile_self).

#### Parameters

The same as [`stream_process()`](#chronon.stream_process), without `pid`. All
are keyword-only, and `interval_us` replaces `sample_interval_us`.

**Returns:** [`ProcessRecordStream`](#chronon.types.ProcessRecordStream)

**Raises:** the same errors as [`stream_process()`](#chronon.stream_process).

**Example:**

```python
with chronon.stream_self(duration_secs=0.5) as records:
    print(sum(len(record.threads) for record in records), "samples")
```

---

### `chronon.read_profile` {#chronon.read_profile}

```python
chronon.read_profile(path: str | PathLike[str]) -> Profile
```

Load a binary profile into a [`Profile`](#chronon.types.Profile), which you can
iterate over to read each [`Sample`](#chronon.types.Sample).

The file can come from [`profile_process()`](#chronon.profile_process),
[`profile_self()`](#chronon.profile_self), or `chronon run --format binary`.
Files from the CLI store the frames of each stack in the opposite order. See
[Frames and their ordering](concepts.md#frames-and-their-ordering).

This version of Chronon reads only binary format v5. To use an older file,
export it with the Chronon version that created it. See
[Binary format compatibility](../guide/how-to.md#binary-format-compatibility).

#### Parameters

| Name | Type and default | Description |
|---|---|---|
| `path` | `str | PathLike[str]`<br>*required* | Path of the binary file. |

**Returns:** [`Profile`](#chronon.types.Profile)

**Raises:** `IOError` if the file does not exist, is not readable, or is not a
valid Chronon binary profile.

**Example:**

```python
profile = chronon.read_profile("profile.bin")
print(f"{profile.sample_count} samples")
```

---

### `chronon.open` {#chronon.open}

```python
chronon.open(path: str | PathLike[str]) -> Profile
```

Alias for [`read_profile()`](#chronon.read_profile).

---

### `chronon.is_python_process` {#chronon.is_python_process}

```python
chronon.is_python_process(pid: int) -> bool
```

Check whether a process runs a Python that Chronon can profile. Use it before
[`profile_process()`](#chronon.profile_process) when your program discovers
PIDs on its own.

The check reads a small amount of the target's memory. It does not suspend
threads or collect samples. It confirms that:

1. The process is alive and its memory is readable.
2. It contains CPython's `_PyRuntime` structure.
3. That structure holds valid debug offsets, which upstream CPython provides
   from version 3.13.

#### Parameters

| Name | Type and default | Description |
|---|---|---|
| `pid` | `int`<br>*required* | Process ID to check. |

**Returns:** `bool`. `True` means that the process runs upstream CPython 3.13
to 3.15 or Chronon-patched 3.12. `False` means that it runs something else or
that Chronon could not find out. A later attach can still fail after `True`,
for example because the process has exited.

**Raises:**

- `ValueError` if the PID is not positive.
- `PermissionError` if the OS denies access to the process.

**Example:**

```python
if chronon.is_python_process(12345):
    job = chronon.profile_process(12345, "profile.bin")
```

---

### `chronon.load_ipython_extension` {#chronon.load_ipython_extension}

```python
chronon.load_ipython_extension(ipython) -> None
```

Register the `%%profile` cell magic in an IPython or Jupyter session.

IPython calls this function when you run `%load_ext chronon`, so you do not
normally call it yourself. It raises `ImportError` if IPython is not installed.
See [Jupyter Integration](jupyter.md) for the magic.

### `chronon.unload_ipython_extension` {#chronon.unload_ipython_extension}

```python
chronon.unload_ipython_extension(ipython) -> None
```

IPython calls this function when you run `%unload_ext chronon`. It currently
does nothing: the `%%profile` magic stays registered until the kernel restarts.

---

## Enumerations

### `chronon.types.SamplingMode` {#chronon.types.SamplingMode}

```python
class chronon.types.SamplingMode
```

Selects which samples a capture keeps, based on what each thread was doing at
that moment.

| Value | Member | Description |
|------:|--------|-------------|
| `0` | `SamplingMode.All` | Keep every sample. This is wall-clock profiling: it shows compute time, I/O, sleeps, and waits for the GIL. |
| `1` | `SamplingMode.CpuOnly` | Keep the samples of threads that the OS reports as running. On Linux, this includes threads that are ready to run and wait for a CPU. |
| `2` | `SamplingMode.GilOnly` | Keep the samples of threads that held the GIL, to show which code occupies the interpreter lock. |
| `3` | `SamplingMode.Exception` | Keep the samples of threads with an active exception, to find code that uses exceptions for control flow. The target must run Python 3.15; other versions produce no samples. |

`SamplingMode.All` is the CLI's `--mode wall`, which does not collect CPU state.
`SamplingMode.CpuOnly` discards everything that was off CPU. Neither can tell
you what fraction of the time was spent on CPU. For that, capture with the CLI's
`--mode all`, which keeps every sample and records CPU state.

Members compare equal to their integer values, and `int()` converts them.
`SamplingMode` is not a standard Python `enum`, however: members have no `name`
or `value` attribute and cannot be dictionary keys, and you cannot iterate over
the class. A plain integer passed as `mode` raises `TypeError`.

**Example:**

```python
mode = chronon.types.SamplingMode.CpuOnly
assert mode == 1
assert int(mode) == 1
```

See [Profiling modes](../guide/concepts.md#profiling-modes-and-thread-state)
for when to use each mode, with side-by-side flamegraphs, and
[Sampling modes](concepts.md#sampling-modes-and-what-they-filter) for how the
filter works.

---

### `chronon.types.JobState` {#chronon.types.JobState}

```python
class chronon.types.JobState
```

State of a background job, returned by
[`ProfileProcessJob.poll()`](#chronon.types.ProfileProcessJob.poll). Like
[`SamplingMode`](#chronon.types.SamplingMode), its members compare equal to
integers, but it is not a standard Python `enum`.

| Value | Member | Description |
|------:|--------|-------------|
| `0` | `JobState.Pending` | The capture has not started yet. |
| `1` | `JobState.Running` | The job is collecting samples. |
| `2` | `JobState.Done` | The duration expired or the target exited, and the output file is ready. |
| `3` | `JobState.Failed` | The capture stopped with an error, such as an output file that Chronon cannot write or 100 failed ticks in a row. `wait()` raises the error. |
| `4` | `JobState.Cancelled` | `cancel()` stopped the job. The output file holds the samples collected until then. |

---

## Classes

### `chronon.types.ProfileProcessJob` {#chronon.types.ProfileProcessJob}

```python
class chronon.types.ProfileProcessJob
```

Handle for a background capture, returned by
[`profile_process()`](#chronon.profile_process) and yielded by
[`profile_self()`](#chronon.profile_self).

A job belongs to the process that created it. After `os.fork()`, its methods
raise `RuntimeError` in the child.

```python
job = chronon.profile_process(
    pid=12345,
    output_path="out.bin",
    duration_secs=10.0,
)
print(f"State: {job.poll()}")    # JobState.Running
result = job.wait(timeout=30.0)  # blocks until the capture ends
print(f"Collected {result.sample_count} samples")
```

#### Properties

| Property | Type | Description |
|----------|------|-------------|
| `pid` | `int` | Process ID of the target. |
| `output_path` | `Path` | Path of the binary file. |
| `done` | `bool` | `True` once the job is done, failed, or cancelled. |

#### `ProfileProcessJob.poll` {#chronon.types.ProfileProcessJob.poll}

```python
ProfileProcessJob.poll() -> JobState
```

Return the current state of the job without blocking.

**Returns:** [`JobState`](#chronon.types.JobState)

#### `ProfileProcessJob.cancel` {#chronon.types.ProfileProcessJob.cancel}

```python
ProfileProcessJob.cancel() -> None
```

Ask the job to stop early. The call returns at once, and the job then writes
the samples collected so far. Call [`wait()`](#chronon.types.ProfileProcessJob.wait)
before you read the file.

#### `ProfileProcessJob.snapshot` {#chronon.types.ProfileProcessJob.snapshot}

```python
ProfileProcessJob.snapshot(output: str | PathLike[str] | None = None) -> Path
```

Write the samples collected so far to a separate file while the capture
continues. This does the same as the `snapshot` command on the CLI's `--control`
channel.

The call blocks until the snapshot file is complete. It releases the GIL while
it waits, so your other threads keep running.

| Name | Type and default | Description |
|---|---|---|
| `output` | `str | PathLike[str] | None`<br>default `None` | Path of the snapshot file. `None` adds a sequence number to the job's output path, as in `profile.001.bin` and `profile.002.bin`. |

**Returns:** `Path` of the snapshot file.

**Raises:**

- `RuntimeError` if the job is done, failed, or cancelled.
- `IOError` if Chronon cannot write the snapshot file.

**Example:**

```python
import time

job = chronon.profile_process(
    pid=12345,
    output_path="profile.bin",
    duration_secs=30.0,
)

time.sleep(5.0)
first = job.snapshot()             # profile.001.bin
time.sleep(5.0)
second = job.snapshot()            # profile.002.bin
named = job.snapshot("check.bin")  # check.bin

# Each snapshot is a complete profile
profile = chronon.read_profile(first)
print(f"The first snapshot has {profile.sample_count} samples")
```

See [How to take snapshots during profiling](how-to.md#how-to-take-snapshots-during-profiling)
for recipes.

#### `ProfileProcessJob.wait` {#chronon.types.ProfileProcessJob.wait}

```python
ProfileProcessJob.wait(timeout: float | None = None) -> ProfileRunResult
```

Block until the capture ends, then return the result. When `wait()` returns, the
output file is complete and ready for [`read_profile()`](#chronon.read_profile).
A cancelled job returns the result for the samples collected before it stopped.

| Name | Type and default | Description |
|---|---|---|
| `timeout` | `float | None`<br>default `None` | Maximum time to wait, in seconds. `None` waits without a limit. |

**Returns:** [`ProfileRunResult`](#chronon.types.ProfileRunResult)

**Raises:**

- `TimeoutError` if the timeout expires first. The capture continues, so you can
  call `wait()` again or `cancel()`.
- `ValueError` if the timeout is negative or not finite.
- `IOError` if Chronon cannot write the output file.
- `PermissionError` if the OS denies access to the target during the capture.
- `RuntimeError` if 100 ticks in a row fail, or if a cancelled job could not
  write its output.

---

### `chronon.types.ProfileRunResult` {#chronon.types.ProfileRunResult}

```python
class chronon.types.ProfileRunResult
```

Summary of a finished capture, returned by
[`ProfileProcessJob.wait()`](#chronon.types.ProfileProcessJob.wait).

#### Properties

| Property | Type | Description |
|----------|------|-------------|
| `pid` | `int` | Process ID of the target. |
| `output_path` | `Path` | Path of the binary file. |
| `sample_count` | `int` | Number of samples written: one per captured thread per tick. The number of threads can change between ticks. |
| `duration_secs` | `float` | Measured capture time in seconds. |

---

### `chronon.types.ProcessRecordStream` {#chronon.types.ProcessRecordStream}

```python
class chronon.types.ProcessRecordStream(Iterator[SampleRecord])
```

Iterator over live samples, returned by
[`stream_process()`](#chronon.stream_process) and
[`stream_self()`](#chronon.stream_self). It is also a context manager. After
`os.fork()`, reading or closing the stream in the child raises `RuntimeError`.

```python
with chronon.stream_process(pid=12345, duration_secs=5.0) as records:
    for record in records:
        print(record.timestamp_us, len(record.threads))
```

#### Methods

| Method | Description |
|--------|-------------|
| `__iter__()` | Returns the stream itself. |
| `__next__()` | Blocks until the next [`SampleRecord`](#chronon.types.SampleRecord) arrives and returns it. Raises `StopIteration` when the stream has ended, or the error that stopped the capture. |
| `__enter__()` | Returns the stream itself. |
| `__exit__(...)` | Calls `close()`. |
| `close()` | Stops sampling and discards the records that you have not read. Call it from the thread that reads the stream: while that thread waits for a record, a call from another one raises `RuntimeError`. |

---

### `chronon.types.SampleRecord` {#chronon.types.SampleRecord}

```python
class chronon.types.SampleRecord
```

One tick of a live stream.

#### Properties

| Property | Type | Description |
|----------|------|-------------|
| `timestamp_us` | `int` | Time of the tick in microseconds since the Unix epoch. |
| `threads` | `list[`[`ThreadSnapshot`](#chronon.types.ThreadSnapshot)`]` | One snapshot per thread that matched the mode. The list can be empty. |

---

### `chronon.types.Profile` {#chronon.types.Profile}

```python
class chronon.types.Profile
```

A profile loaded from a binary file by [`read_profile()`](#chronon.read_profile).
You cannot construct one directly.

Iteration yields one [`Sample`](#chronon.types.Sample) per captured thread per
tick, and `len(profile)` returns `sample_count`.

```python
profile = chronon.read_profile("profile.bin")
print(f"Python {'.'.join(map(str, profile.python_version))}")
print(f"{len(profile)} samples")

for sample in profile:
    if len(sample) > 0:
        print(f"Thread {sample.thread_id}: {sample[0].function}")
        break
```

#### Properties

| Property | Type | Description |
|----------|------|-------------|
| `python_version` | `tuple[int, int, int]` | Python version of the target, as `(major, minor, micro)`. |
| `start_timestamp_us` | `int` | Start of the capture in microseconds since the Unix epoch. |
| `sample_interval_us` | `int | None` | Configured time between ticks in microseconds, or `None` if the file does not record one. Python API captures always record it. |
| `sample_count` | `int` | Number of samples: one per captured thread per tick. The number of threads can change between ticks. |
| `profiler_version` | `str | None` | Chronon version that captured the profile, or `None` if not recorded. A merged profile has a version only if all its inputs agree. |
| `host` | `str | None` | Host name of the machine that captured the first process. |
| `user` | `str | None` | Owner of the first process. |
| `command_line` | `str | None` | Command line of the first process. |
| `labels` | `dict[str, str]` | Labels of the first process, from `--label` and `--label-from-env`. Chronon also adds `chronon.sample_interval_ns`, the measured time between ticks in nanoseconds. |
| `processes` | `list[dict[str, object]]` | One dictionary per captured process, with the keys `pid`, `host`, `user`, `command_line`, `name`, and `labels`. |

A merged profile can hold several processes. `host`, `user`, `command_line`,
and `labels` describe only the first one, so read `processes` for the rest.

Chronon can sample more slowly than the configured interval, for example with
`native=True` or on a busy machine. A time computed as samples multiplied by
`sample_interval_us` is then too low. Percentages of `sample_count` are not
affected. To correct a time, use the measured interval:

```python
measured_us = float(profile.labels["chronon.sample_interval_ns"]) / 1000
```

In a job with many ranks, the metadata shows which rank each profile came from.
This example reads a file captured with `chronon run --label rank=0`:

```python
profile = chronon.read_profile("rank0.chronon")
print(f"captured on {profile.host} as {profile.user}")
print(f"command: {profile.command_line}")
print(f"rank: {profile.labels.get('rank')}")
for proc in profile.processes:
    print(proc["pid"], proc["name"], proc["labels"])
```

#### `Profile.__iter__` {#chronon.types.Profile.\_\_iter\_\_}

```python
Profile.__iter__() -> SampleIter
```

<span id="profile__iter__-chronontypesprofileiter"></span>

Iterate over all samples in time order. In a merged profile, the samples come one
process after another, each process in time order.

**Returns:** [`SampleIter`](#chronon.types.SampleIter)

**Example:**

```python
for sample in profile:
    top = sample[0].function if len(sample) > 0 else "(idle)"
    print(f"t={sample.timestamp_us}us  thread={sample.thread_id}  {top}")
```

#### `Profile.has_opcodes` {#chronon.types.Profile.has_opcodes}

```python
Profile.has_opcodes() -> bool
```

Check whether any frame in the profile has an opcode.

**Returns:** `bool`. `False` means that [`Frame.opcode`](#chronon.types.Frame) is
`None` throughout, as in a capture without `opcodes=True`.

---

### `chronon.types.Sample` {#chronon.types.Sample}

```python
class chronon.types.Sample
```

One thread's stack and state at one moment in a recorded profile. You get
samples when you iterate over a [`Profile`](#chronon.types.Profile).

A sample is a sequence of [`Frame`](#chronon.types.Frame) objects, ordered
**innermost (leaf) first**. `sample[0]` is the function that was running,
`sample[-1]` is the outermost caller, and `len(sample)` is the depth of the
stack. Files from `chronon run --format binary` have the opposite order; see
[Frames and their ordering](concepts.md#frames-and-their-ordering). The stack can be
empty, so check the length before you index: an index out of range raises
`IndexError`. Slices are not supported.

#### Properties

| Property | Type | Description |
|----------|------|-------------|
| `thread_id` | `int` | OS thread ID. |
| `process_id` | `int` | OS process ID. |
| `timestamp_us` | `int` | Time of the sample in microseconds since the Unix epoch. Subtract `profile.start_timestamp_us` for the time since the start of the capture. |
| `has_gil` | `bool` | The thread held the GIL. On a free-threaded build, the thread was attached to the interpreter. |
| `on_cpu` | `bool` | The OS reported the thread as running or ready to run. Recorded only with `SamplingMode.CpuOnly` or the CLI's `--mode cpu`, `--mode all`, or `--perf`; otherwise `False`. |
| `cpu_unknown` | `bool` | The runtime state was not known. Always `False` in Python API captures and always `True` in CLI `--perf` captures. |
| `gil_requested` | `bool` | The thread was waiting for the GIL. Recorded for Python 3.15 and Chronon-patched 3.12; otherwise `False`. |
| `has_exception` | `bool` | The thread had an active exception: one that was propagating or being handled in an `except` block. Recorded only for Python 3.15; otherwise `False`. |
| `in_gc` | `bool` | The interpreter was running garbage collection. All threads of that interpreter get this flag, not only the one that collects. |

[`SamplingMode`](#chronon.types.SamplingMode) filters on these same flags:
`CpuOnly` keeps samples with `on_cpu`, `GilOnly` those with `has_gil`, and
`Exception` those with `has_exception`. You can combine them in your own
analysis. In a CLI `--mode all` capture, for example, a sample with `has_gil`
but without `on_cpu` shows a thread that kept other Python threads from running
while it did no work itself.

---

### `chronon.types.Frame` {#chronon.types.Frame}

```python
class chronon.types.Frame
```

One level of the call stack in a recorded [`Sample`](#chronon.types.Sample). You
get frames when you iterate over a sample or index into it.

#### Properties

| Property | Type | Description |
|----------|------|-------------|
| `file` | `str` | Source file of a Python frame. For a native frame, usually the file name of the binary or library, such as `libc.so.6`. CLI `--perf` captures can give a source file. |
| `function` | `str` | Function name. |
| `line` | `int` | Line that was running, counted from 1, or `-1` if unavailable, as for native frames without debug information. |
| `end_line` | `int | None` | Last line of the expression that was running. |
| `column` | `int | None` | Start column of that expression, as a UTF-8 byte offset from 0. |
| `end_column` | `int | None` | End column of that expression, as a UTF-8 byte offset. |
| `opcode` | `int | None` | Bytecode opcode that was running, from 0 to 254. |
| `is_native` | `bool` | `True` for a native frame, `False` for a Python frame. |

`end_line`, `column`, `end_column`, and `opcode` are `None` unless you capture
with `opcodes=True`. For Python frames, a CLI capture with `--opcodes` sets only
`opcode`. Together, the four fields identify the expression on a line that takes
the time. The columns are also `None` where CPython's line table does not have
them.

`str(frame)` gives `function (file:line)`. Frames with the same content are equal
and have the same hash, so you can count them with a `Counter`.

---

### `chronon.types.SampleIter` {#chronon.types.SampleIter}

```python
class chronon.types.SampleIter
```

Iterator over the [`Sample`](#chronon.types.Sample) objects of a profile, returned
by `Profile.__iter__()`. You do not normally use it directly: write
`for sample in profile`.

It implements `__iter__()`, `__next__()`, and `__length_hint__()`, which lets
`list(profile)` allocate its memory in advance.

---

### `chronon.types.FrameIter` {#chronon.types.FrameIter}

```python
class chronon.types.FrameIter
```

Iterator over the [`Frame`](#chronon.types.Frame) objects of a sample, returned by
`Sample.__iter__()`. You do not normally use it directly: write
`for frame in sample`.

It implements `__iter__()`, `__next__()`, and `__length_hint__()`.

---

### `chronon.types.Profiler` {#chronon.types.Profiler}

```python
class chronon.types.Profiler(
    pid: int,
    native: bool = False,
    mode: SamplingMode = SamplingMode.All,
    blocking: bool = False,
    subinterpreters: bool = False,
)
```

Attaches to a running Python process and takes one sampling pass each time you
ask.

[`profile_process()`](#chronon.profile_process) and
[`stream_process()`](#chronon.stream_process) sample on a schedule. With a
`Profiler`, you decide when to sample and what to do with the result. It
attaches once, when you create it, and stays attached for as long as the object
exists, so repeated calls to `sample()` do not pay for another attach.

Use a `Profiler` only from the thread that created it.

#### Constructor parameters

| Name | Type and default | Description |
|---|---|---|
| `pid` | `int`<br>*required* | Process ID of the target. |
| `native` | `bool`<br>default `False` | Capture C, C++, and Rust frames. |
| `mode` | [`SamplingMode`](#chronon.types.SamplingMode)<br>default `SamplingMode.All` | Which threads to return. |
| `blocking` | `bool`<br>default `False` | Stop the target's threads while Chronon reads their stacks. |
| `subinterpreters` | `bool`<br>default `False` | Include all Python interpreters. By default, capture only the main interpreter. |

**Raises:**

- `ValueError` if the PID is not positive.
- `PermissionError` if the OS denies access to the target, or if a process on
  Linux uses `native=True` or `blocking=True` on itself.
- `RuntimeError` if the process does not exist, does not run a supported Python,
  or cannot be attached.

**Example:**

```python
profiler = chronon.types.Profiler(pid=12345)
for thread in profiler.sample():
    top = thread.frames[0].function if thread.frames else "(idle)"
    print(f"Thread {thread.id}: {top}")
```

#### `Profiler.sample` {#chronon.types.Profiler.sample}

```python
Profiler.sample() -> list[ThreadSnapshot]
```

Sample every thread of the target once.

**Returns:** a list with one [`ThreadSnapshot`](#chronon.types.ThreadSnapshot) per
thread that matches the mode.

**Raises:**

- `RuntimeError` if the sample fails, for example because the target has exited.
- `PermissionError` if the OS denies access to the target.

See [How to stream live data](how-to.md#how-to-stream-live-data-without-saving-to-disk)
for watchdogs and dashboards.

#### `Profiler.python_version` {#chronon.types.Profiler.python_version}

```python
Profiler.python_version() -> tuple[int, int, int]
```

Get the Python version of the target.

**Returns:** `tuple[int, int, int]`, as `(major, minor, micro)`.

**Example:**

```python
major, minor, micro = profiler.python_version()
print(f"Target is Python {major}.{minor}.{micro}")
```

---

## Type definitions

The remaining classes hold results. `ThreadSnapshot` and `FrameSnapshot` come
from live samples, and the others hold the aggregated data behind the heatmap.
Import them from `chronon.types` when you want them in type annotations:

```python
from chronon.types import (
    ThreadSnapshot,
    FrameSnapshot,
    HeatmapData,
    RuntimeStats,
    CollapsedStack,
    LineOpcodeStat,
    OpcodePosition,
)
```

### `chronon.types.ThreadSnapshot` {#chronon.types.ThreadSnapshot}

```python
class ThreadSnapshot
```

One thread's stack and state at one moment in a live sample. It comes from
[`Profiler.sample()`](#chronon.types.Profiler.sample) or
[`SampleRecord.threads`](#chronon.types.SampleRecord).

| Property | Type | Description |
|----------|------|-------------|
| `id` | `int` | OS thread ID. |
| `interpreter_id` | `int` | Interpreter that owns the innermost Python frames. With `subinterpreters=True`, `<interpreter N>` frames mark the other interpreters on the same thread. |
| `has_gil` | `bool` | The thread held the GIL. On a free-threaded build, the thread was attached to the interpreter. |
| `on_cpu` | `bool` | The OS reported the thread as running or ready to run. Recorded only with `SamplingMode.CpuOnly`; otherwise `False`. |
| `cpu_unknown` | `bool` | The runtime state was not known. Always `False` in live samples. |
| `gil_requested` | `bool` | The thread was waiting for the GIL. Recorded for Python 3.15 and Chronon-patched 3.12; otherwise `False`. |
| `has_exception` | `bool` | The thread had an active exception: one that was propagating or being handled in an `except` block. Recorded only for Python 3.15; otherwise `False`. |
| `in_gc` | `bool` | The interpreter was running garbage collection. All threads of that interpreter get this flag, not only the one that collects. |
| `frames` | `list[`[`FrameSnapshot`](#chronon.types.FrameSnapshot)`]` | The stack, innermost (leaf) first. Can be empty. |

The recorded equivalent is [`Sample`](#chronon.types.Sample), whose frames can
also carry columns and opcodes. See
[Live data vs recorded data](concepts.md#live-data-vs-recorded-data).

---

### `chronon.types.FrameSnapshot` {#chronon.types.FrameSnapshot}

```python
class FrameSnapshot
```

One level of the call stack in a [`ThreadSnapshot`](#chronon.types.ThreadSnapshot).

| Property | Type | Description |
|----------|------|-------------|
| `function` | `str` | Function name. |
| `file` | `str` | Source file of a Python frame, or the file name of the binary or library for a native frame. |
| `line` | `int` | Line that was running, or `-1` if unavailable. |
| `is_native` | `bool` | `True` for a native frame, `False` for a Python frame. |

`str(frame)` gives `function (file:line)`. The recorded equivalent is
[`Frame`](#chronon.types.Frame), which adds `end_line`, `column`, `end_column`,
and `opcode`.

---

### `chronon.types.HeatmapData` {#chronon.types.HeatmapData}

```python
class HeatmapData
```

Data behind the heatmap of one source file. The
[rendering helpers](jupyter.md#programmatic-rendering-helpers) build it
internally, and no public function returns it. Leaf frames and stack order are
correct only for files captured with the Python API; see
[Frames and their ordering](concepts.md#frames-and-their-ordering).

| Property | Type | Description |
|----------|------|-------------|
| `cumulative_line_times` | `dict[int, int]` | Time per line number in microseconds, including the functions that the line calls. |
| `self_line_times` | `dict[int, int]` | Time per line number in microseconds, counted only when the line is in the leaf frame. |
| `opcode_stats` | `list[`[`LineOpcodeStat`](#chronon.types.LineOpcodeStat)`]` | Opcode counts of the leaf frames. Empty without `opcodes=True`. |
| `runtime_stats` | [`RuntimeStats`](#chronon.types.RuntimeStats) | Counts of the thread-state flags. |
| `collapsed_stacks` | `list[`[`CollapsedStack`](#chronon.types.CollapsedStack)`]` | Each distinct stack with its count, for flamegraph tools. |

---

### `chronon.types.RuntimeStats` {#chronon.types.RuntimeStats}

```python
class RuntimeStats
```

Number of samples with each thread-state flag, from
[`HeatmapData.runtime_stats`](#chronon.types.HeatmapData).

One sample can count in several fields: a thread can be on CPU and hold the GIL
at the same time. Divide a field by `total_samples` to get a fraction. The flags
have the meanings and limits described under [`Sample`](#chronon.types.Sample).

| Property | Type | Description |
|----------|------|-------------|
| `total_samples` | `int` | Samples counted. The notebook heatmap counts only samples where the cell's thread was running the cell's code. |
| `gil_held` | `int` | Samples where the thread held the GIL. |
| `gil_requested` | `int` | Samples where the thread was waiting for the GIL, a sign of contention. Always 0 on Python 3.13 and 3.14. |
| `on_cpu` | `int` | Samples where the thread was running or ready to run. |
| `cpu_unknown` | `int` | Samples where the runtime state was not known, as in CLI `--perf` captures. |
| `has_exception` | `int` | Samples where the thread had an active exception. Always 0 before Python 3.15. |
| `gc_samples` | `int` | Samples where the interpreter was running garbage collection. |

You can also count the flags of any [`Profile`](#chronon.types.Profile) yourself. See
[How to understand whether your code is CPU-bound or I/O-bound](how-to.md#how-to-understand-whether-your-code-is-cpu-bound-or-io-bound).

---

### `chronon.types.CollapsedStack` {#chronon.types.CollapsedStack}

```python
class CollapsedStack
```

One distinct call stack and the number of samples that had it.

| Property | Type | Description |
|----------|------|-------------|
| `stack` | `str` | Frames joined by semicolons, outermost first, each in the format `function (file:line)`. Files are base names, and the analyzed source file appears as `<cell>`. |
| `count` | `int` | Number of samples with this stack. |

Written as `stack count` lines, the entries work with
[flamegraph.pl](https://github.com/brendangregg/FlameGraph) and
[Speedscope](https://www.speedscope.app/). See
[How to export profile data](how-to.md#how-to-export-profile-data-for-external-tools)
for a complete example.

---

### `chronon.types.LineOpcodeStat` {#chronon.types.LineOpcodeStat}

```python
class LineOpcodeStat
```

Number of samples in which one opcode was running on one line, from
[`HeatmapData.opcode_stats`](#chronon.types.HeatmapData).

| Property | Type | Description |
|----------|------|-------------|
| `line` | `int` | Source line number. |
| `opcode` | `int` | Bytecode opcode. |
| `count` | `int` | Number of samples with this line and opcode. |
| `positions` | `list[`[`OpcodePosition`](#chronon.types.OpcodePosition)`]` | The same samples split by column span, most frequent first. |

---

### `chronon.types.OpcodePosition` {#chronon.types.OpcodePosition}

```python
class OpcodePosition
```

Number of samples for one column span within a
[`LineOpcodeStat`](#chronon.types.LineOpcodeStat).

| Property | Type | Description |
|----------|------|-------------|
| `column` | `int` | Start column, as a UTF-8 byte offset from 0. This is how CPython's code objects count columns. |
| `end_column` | `int` | End column, as a UTF-8 byte offset. |
| `count` | `int` | Number of samples with this column span. |

See
[How to capture and analyze per-opcode hotspot data](how-to.md#how-to-capture-and-analyze-per-opcode-hotspot-data)
for a complete example.
