<p align="center">
  <img src="https://raw.githubusercontent.com/hudson-trading/chronon/main/images/logo.png" alt="Chronon" width="400">
</p>

<h1 align="center">Chronon</h1>

<p align="center">
  See where your Python program spends its time, down to the C, C++, and Rust beneath it.
</p>

<p align="center">
  <a href="https://github.com/hudson-trading/chronon/actions/workflows/test.yml?query=branch%3Amain+event%3Apush"><img src="https://github.com/hudson-trading/chronon/actions/workflows/test.yml/badge.svg?branch=main&amp;event=push" alt="Tests on main"></a>
  <a href="https://github.com/hudson-trading/chronon/actions/workflows/docs-pages.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/hudson-trading/chronon/docs-pages.yml?branch=main&amp;label=docs" alt="Documentation build"></a>
  <a href="https://github.com/hudson-trading/chronon/actions/workflows/release.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/hudson-trading/chronon/release.yml?branch=main&amp;label=release" alt="Release workflow"></a>
  <a href="https://pypi.org/project/chronon-profiler/"><img src="https://img.shields.io/pypi/v/chronon-profiler?label=PyPI" alt="PyPI"></a>
  <a href="https://crates.io/crates/chronon-profiler"><img src="https://img.shields.io/crates/v/chronon-profiler" alt="crates.io"></a>
</p>

<p align="center">
  <a href="#installation">Installation</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#supported-platforms">Supported platforms</a> ·
  <a href="https://hudson-trading.github.io/chronon/">Documentation</a> ·
  <a href="https://github.com/hudson-trading/chronon/releases/latest">Latest release</a> ·
  <a href="https://github.com/hudson-trading/chronon/blob/main/CHANGELOG.md">Changelog</a>
</p>

Chronon is a sampling profiler for Python and native code on Linux and macOS. It takes
snapshots of a program's call stacks, 100 times per second by default, and draws them as
a flamegraph: the wider a function, the more time it took.

It works from the outside. Chronon runs as a separate process and reads the stacks from
the program's memory, so you do not have to change the code. It can start the program for
you, or attach by PID to one that is already running. By default, it does not stop the
program's threads.

With Chronon you can:

- find the functions that take the most time, and tell computing apart from waiting;
- follow a Python call into C, C++, and Rust code in the same flamegraph;
- see what a stuck process is doing at this moment, with its source lines and local variables;
- profile a whole tree of worker processes;
- write to the viewer you already use, such as Firefox Profiler, Speedscope, Perfetto, or pprof.

## Installation

To use the **command-line tools** across projects, install
[`chronon-profiler` from PyPI](https://pypi.org/project/chronon-profiler/)
with [uv](https://docs.astral.sh/uv/getting-started/installation/). Chronon can profile
CPython 3.13 through 3.15.

```bash
uv tool install chronon-profiler
chronon --version
```

If your shell cannot find `chronon`, run `uv tool update-shell` and open a new terminal.

To use the **Python API and command-line tools** in a uv project, run these
commands in the project directory:

```bash
uv add chronon-profiler
source .venv/bin/activate
```

Use `import chronon` in Python. For Jupyter support, run
`uv add "chronon-profiler[jupyter]"`.

You can also [download an archive](#supported-platforms) or install the
command-line tools from [crates.io](https://crates.io/crates/chronon-profiler) with Cargo.
If you installed the old standalone `chronon-query` crate, run
`cargo uninstall chronon-query` first:

```bash
cargo install --locked chronon-profiler
```

Use `chronon` to record profiles and `chronon-query` to read binary profiles as JSON.
If your release lacks `chronon-query`, [build from source](#build-from-source).

## Quick start

Put `chronon run --` in front of the command that starts your program:

```console
$ chronon run -- python3 app.py
● Running: python3 app.py
● Attaching to process 2212928...
● Profiling (Ctrl-C to stop)...

● Collected 405 sample records in 4.1s
● Writing to profile.svg...
● Wrote profile to profile.svg
```

Open `profile.svg` in a browser. Click a function to zoom in, and search with Ctrl+F.
This is the flamegraph of a small NumPy program. Each function sits on top of its caller, so
the widest function near the top, `convolve`, is the first place to look:

<p align="center">
  <img src="https://raw.githubusercontent.com/hudson-trading/chronon/main/docs/images/getting_started.svg" alt="Flamegraph of a NumPy program in which convolve, called by smooth, is the widest function near the top" width="880">
</p>

To profile a process that is already running, give its PID and a duration:

```bash
chronon run --pid 12345 --duration 30s
```

If the system refuses access to that process, see [Platform permissions](#platform-permissions).

To see what a process is doing at this moment, dump its stacks. Add `--locals` to include
local variables:

```console
$ chronon dump 2758916
● Stack dump for PID 2758916
  Command line: python3 long_running.py

  Interpreter #0

    ◎ Thread 2758916 CPU
      Frame 0  generate_signal @ /home/me/demo/first_profile.py:8:36
          >  8 |     return np.sin(2 * np.pi * t) + rng.standard_normal(n) * 0.5

      Frame 1  run_analysis @ /home/me/demo/first_profile.py:21:14
          > 21 |     signal = generate_signal()

      Frame 2  <module> @ /home/me/demo/long_running.py:9:5
          >  9 |     run_analysis()
```

The [tutorial](https://hudson-trading.github.io/chronon/guide/tutorial/) builds this
example step by step and shows how to read the results.

### Native code and worker processes

Use `--native` to include C, C++, and Rust frames. This example writes a trace for
[Firefox Profiler](https://profiler.firefox.com/), which shows the samples over time:

```bash
chronon run --pid 12345 --duration 30s --native --format gecko -o profile.gecko.json
```

For a program without Python, use `--native-only`:

```bash
chronon run --native-only -- ./my-program --its-argument
```

To combine child processes in one profile, use `--subprocesses --merge`. This example
also records the target's `JOB_ID` environment variable as a label, then converts the
recording for [Speedscope](https://www.speedscope.app/):

```bash
chronon run --subprocesses --merge -f binary --label-from-env JOB_ID -- python3 worker.py
chronon replay profile.bin -f speedscope -o profile.speedscope.json
```

### Perf mode (Linux)

Use `--perf` to record CPU samples through Linux perf events. It adds kernel frames to the
Python and native stacks, and it measures CPU time only:

```bash
chronon run --perf -- python3 script.py
```

- Add `--subprocesses` to include child processes in the same profile.
- Pass `--kernel false` to leave out kernel frames. If kernel stacks are unavailable,
  Chronon warns and continues with user-space stacks.
- All output formats work, and `chronon replay` reads the binary output.

Python must publish its function names for perf. Chronon sets `PYTHONPERFSUPPORT=1` for the
Python commands that it starts. If you attach with `--pid`, the target must already run with
`-X perf` or `PYTHONPERFSUPPORT=1`. Otherwise Chronon warns and records the stacks that it can.

## Supported platforms

Use the static Linux build on Alpine Linux and on systems with glibc older than 2.34.

| Platform | x86-64 | Arm64 | Python wheels |
|---|---|---|---|
| Linux, glibc 2.34 or later | [Download][gnu-x86] | [Download][gnu-arm] | Both architectures |
| Linux, static musl | [Download][musl-x86] | [Download][musl-arm] | None |
| macOS | No binary | [Download][mac-arm] | Apple Silicon |

[gnu-x86]: https://github.com/hudson-trading/chronon/releases/latest/download/chronon-profiler-x86_64-unknown-linux-gnu.tar.gz
[gnu-arm]: https://github.com/hudson-trading/chronon/releases/latest/download/chronon-profiler-aarch64-unknown-linux-gnu.tar.gz
[musl-x86]: https://github.com/hudson-trading/chronon/releases/latest/download/chronon-profiler-x86_64-unknown-linux-musl.tar.gz
[musl-arm]: https://github.com/hudson-trading/chronon/releases/latest/download/chronon-profiler-aarch64-unknown-linux-musl.tar.gz
[mac-arm]: https://github.com/hudson-trading/chronon/releases/latest/download/chronon-profiler-aarch64-apple-darwin.tar.gz

**Python wheels** support CPython 3.12 through 3.15 and free-threaded
CPython 3.14 and 3.15. On other platforms and builds, such as Alpine, Intel Macs, or
free-threaded 3.13, pip builds from source and needs a Rust toolchain.

**Python stack capture** supports CPython 3.13 through 3.15, with or without
the GIL.
CPython 3.12 requires Chronon's debug-offset patch in the target interpreter.

Native-only profiles do not require Python. Only Linux supports `--perf`,
`--syscalls`, `--otel-context`, `--with-gsym`, and core dump analysis.

<details>
<summary>Verify and install a standalone CLI archive</summary>

Download the corresponding `.sha256` file from the [latest release](https://github.com/hudson-trading/chronon/releases/latest).
In the download directory, check the archive for your platform.

On Linux, set `archive` to the name of your download. This example uses the
static x86-64 build.

```bash
archive=chronon-profiler-x86_64-unknown-linux-musl.tar.gz
sha256sum -c "$archive.sha256"
```

On macOS, use the Apple Silicon archive:

```bash
archive=chronon-profiler-aarch64-apple-darwin.tar.gz
sed '/^[[:space:]]*$/d' "$archive.sha256" | shasum -a 256 -c -
```

If the result is `OK`, install both commands in a directory on your `PATH`:

```bash
tar -xzf "$archive"
mkdir -p "$HOME/.local/bin"
dir=${archive%.tar.gz}
install -m 0755 "$dir/chronon" "$dir/chronon-query" "$HOME/.local/bin/"
export PATH="$HOME/.local/bin:$PATH"
chronon --version
chronon-query --version
```

</details>

## Commands and capabilities

`chronon run` supports wall-clock, CPU, GIL, thread-state, and exception modes. Exception
mode needs Python 3.15. While it records, you can pause it, resume it, or take a snapshot
through a FIFO or Unix socket.

| Command | Purpose | Notable capabilities |
|---|---|---|
| `chronon run` | Record a live process or launched command | Sampling modes and rates, native stacks, opcodes, syscalls, subprocesses, labels, runtime control, Pyroscope streaming, and multiple output formats |
| `chronon dump` | Print an immediate stack snapshot | Source context, locals, opcodes, native frames, syscalls, subprocess trees, and Linux core files |
| `chronon replay` | Convert or combine binary profiles | Format conversion, multi-profile merging, downsampling, opcode labels, and importlib filtering |

Run `chronon <command> --help` for the options of your installed version. The
[CLI reference](https://hudson-trading.github.io/chronon/guide/cli-reference/)
documents every flag, default, interaction, and environment variable.

For profile analysis with an LLM agent, see the
[LLM Support guide](https://hudson-trading.github.io/chronon/guide/llm-support/).
It explains how to use `chronon-query` and install its skill for Codex or Claude Code.

## Output formats

| Format | CLI value | Destination |
|---|---|---|
| Interactive flamegraph | `flamegraph` | Self-contained `.svg` file |
| Firefox Profiler | `gecko` | JSON for [Firefox Profiler](https://profiler.firefox.com/) |
| Speedscope | `speedscope` | JSON for [Speedscope](https://www.speedscope.app/) |
| Perfetto trace | `chrometrace` | Streaming protobuf for [Perfetto](https://ui.perfetto.dev/) |
| Collapsed stacks | `stackcollapse` | Folded text for the FlameGraph toolchain |
| pprof | `pprof` | Gzip-compressed protobuf for `go tool pprof` and compatible tools |
| Chronon binary | `binary` | Optionally compressed, replayable `.bin` recording |
| Grafana Pyroscope | `pyroscope` | Remote pprof stream. You can add one local format |

Binary recordings retain process identity, timestamps, Python version,
sampling interval, host, user, command line, and custom labels. Use
`chronon replay` to render them later or merge recordings from several
processes.

## Platform permissions

Chronon reads the memory of another process, so the operating system has to allow it.

On Linux, `chronon run -- ...` normally works without setup, because the default Yama
setting (`ptrace_scope` 1) lets a process inspect the programs that it starts. Attaching to
other processes with `--pid` can need a lower `ptrace_scope`, `CAP_SYS_PTRACE`, or root.

`chronon run --perf` uses Linux perf events instead of ptrace and needs Linux 6.0 or newer.
With the upstream default, `kernel.perf_event_paranoid=2`, you can record the user-space
frames of your own processes. Kernel frames need a value of 1 or lower, `CAP_PERFMON`, or
root. Some distributions use a stricter default that blocks perf events for ordinary users.

In a container, add `SYS_PTRACE` if the target runs as another user or `ptrace_scope` blocks
the attachment, and `PERFMON` for `--perf`.

On macOS, live profiling uses `task_for_pid`. Run Chronon with `sudo`
or [sign a local build with the debugger entitlement](#build-from-source).

See the [permissions guide](https://hudson-trading.github.io/chronon/guide/how-to/#how-to-set-up-platform-permissions)
for commands and troubleshooting advice.

## Python API

The `chronon` Python package can capture in the background, stream live samples, take a
single sample, profile its own process, and analyze binary profiles. It also adds a cell
magic to IPython and Jupyter. This example records a process for 10 seconds and prints
every frame:

```python
import chronon

job = chronon.profile_process(
    pid=12345,
    output_path="profile.bin",
    duration_secs=10,
)
result = job.wait()
profile = chronon.read_profile(result.output_path)

for sample in profile:
    for frame in sample:
        print(frame.function, frame.file, frame.line)
```

Start with the [Python API guide](https://hudson-trading.github.io/chronon/python-api/)
and its [reference](https://hudson-trading.github.io/chronon/python-api/reference/).

## Release integrity

GitHub releases are immutable and include:

- SHA-256 files for each platform archive and the source archive;
- a combined `sha256.sum`;
- a cargo-dist release manifest;
- a CycloneDX software bill of materials;
- a GitHub release attestation.

After a download, check the asset's checksum locally. With a recent GitHub CLI, you can
also verify the attestations of the release and its assets:

```bash
gh release verify v0.17.1 --repo hudson-trading/chronon
gh release verify-asset v0.17.1 chronon-profiler-aarch64-apple-darwin.tar.gz \
  --repo hudson-trading/chronon
```

## Development

### Build from source

Install a stable Rust toolchain and a C compiler. Then build both commands:

```bash
git clone https://github.com/hudson-trading/chronon.git
cd chronon
cargo build --release --locked -p chronon-profiler --bins
```

On macOS, you can sign `chronon` with the debugger entitlement before installation:

```bash
scripts/codesign_macos_debugger.sh target/release/chronon
```

Install both commands in a directory on your `PATH`:

```bash
sudo install -m 0755 target/release/chronon target/release/chronon-query /usr/local/bin/
```

To build the Python package from the same checkout, use [uv](https://docs.astral.sh/uv/).

```bash
uv sync --extra dev
uv run python -c "import chronon; print(chronon.__version__)"
uv run chronon --version
uv run chronon-query --version
```

Use `uv run` for each command or activate the environment once.

```bash
source .venv/bin/activate
```

### Development commands

The Makefile exposes the common workflows:

```bash
make help
make build
make lint
make py-check
make py-test
make test
```

Some integration tests require the same ptrace or macOS task-port permissions
as normal profiling. See [CONTRIBUTING.md](CONTRIBUTING.md) for the development
setup, [RELEASE.md](RELEASE.md) for the maintainer release process, and
[CHANGELOG.md](CHANGELOG.md) for user-visible changes.

## License

Chronon is licensed under the [MIT License](LICENSE).

Dependencies and adapted source retain their own licenses. See the
[third-party notices](THIRD_PARTY_NOTICES.txt) and the
[Licenses documentation](https://hudson-trading.github.io/chronon/licenses/).
