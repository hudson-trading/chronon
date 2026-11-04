# CLI 参考 { #cli-reference }

Chronon 的完整命令与选项参考。如需按任务入门的教程，请从 [教程](tutorial.md) 开始。关于模式选择的指导，请参阅 [概念：分析模式](concepts.md#profiling-modes-and-thread-state)。


## 命令 { #commands }

Chronon 提供三个子命令：

| 命令 | 用途 |
|---------|---------|
| `run` | 分析进程并生成输出 |
| `dump` | 单次栈转储，附带源码上下文 |
| `replay` | 将二进制 profile 转换为其他输出格式 |


---


## `chronon run` { #chronon-run }

通过附加到正在运行的 PID 或启动一条命令来分析进程。

```
chronon run [OPTIONS] [-- COMMAND...]
chronon run --pid <PID> [OPTIONS]
```

### 目标选择 { #target-selection }

以下选项必须指定其一：

| 选项 | 说明 |
|--------|-------------|
| `--pid <PID>`, `-p <PID>` | 按 PID 附加到正在运行的进程 |
| `-- COMMAND...` | 启动一条命令并对其进行分析 |

Chronon 很灵活，但仍然要求你选择一个实际的目标。


### 采样选项 { #sampling-options }

关于如何选择 `wall`、`cpu`、`gil`、`all` 和
`exception` 的实用指导，请参阅 [概念：分析模式](concepts.md#profiling-modes-and-thread-state)。

| 选项 | 默认值 | 说明 |
|--------|---------|-------------|
| `--rate <RATE>`, `-r <RATE>` | `100` | 每个被捕获线程的采样率。取值：`100`、`1k`、`10k`、`100k`、`1m`，也可用 `12.3k` 这样的小数，或用 `0`/`max` 表示最大值 |
| `--duration <DURATION>`, `-d <DURATION>` | `0` | 分析时长。接受单位后缀：`30`、`30s`、`1.5m`、`250ms`、`2h`。不带单位的数字表示秒。`0` 表示持续到进程退出或按下 Ctrl+C |
| `--mode <MODE>` | `wall` | 采样 (sampling) 模式：`wall`、`cpu`、`gil`、`all`、`exception` |
| `--blocking` | 关闭 | 每次采样时挂起线程，以获得一致的快照 |
| `--syscalls` | 关闭 | 在 Linux 上，将当前阻塞的系统调用作为合成叶子帧加入，并尽可能解析资源和路径 |

!!! warning "高采样率配合 `--blocking` 可能拖慢目标进程"

    阻塞模式在每次采样时暂停线程。在很高的采样率下，暂停时间可能占据大部分运行时间。请从 `--rate 1k` 开始，仅在需要时再向上调整。

`--syscalls` 在每次栈捕获之后立即从 `/proc/<pid>/task/<tid>/syscall`
获取一个尽力而为的快照。文件描述符通过被采样任务的 `/proc/<tid>/fd` 解析；在权限允许时，路径名指针从
`/proc/<pid>/mem` 读取。这些查找与系统调用快照并非原子操作，因此如果目标进程同时替换了某个描述符或路径名，显示的资源可能出现竞态。如果参数无法解码，系统调用名仍会成为所捕获栈之下最深的叶子帧。它在 Firefox Profiler 中出现在该位置，在传统的根在底部的 flamegraph 中则显示为最顶层的条带。这一功能假定目标进程与 Chronon 使用相同的 Linux 系统调用 ABI。该标志与 `--gecko-skip-idle` 冲突，因为后者会丢弃本功能要展示的阻塞样本。


### 栈选项 { #stack-options }

关于 Python + 原生混合栈的行为与取舍，请参阅
[操作指南：混合栈](how-to.md#how-to-capture-hybrid-python-native-stacks)。

| 选项 | 默认值 | 说明 |
|--------|---------|-------------|
| `--native` | 关闭 | 捕获 Python + 原生 (C/C++/Rust) 混合栈 |
| `--native-only` | 关闭 | 作为原生二进制程序进行分析，跳过 Python 检测 |
| `--subinterpreters` | 关闭 | 包含所有 Python 解释器；默认只采样主解释器 |
| `--native-all-threads` | 关闭 | 采样所有操作系统线程，而不仅是 Python 线程（需要 `--native`） |
| `--native-symbols <LEVEL>` | `full` | 原生符号详细程度：`dynsym` 只读取导出的 ELF 动态符号，不需要调试文件；`functions` 解析所有可用的函数名，不使用 DWARF；`full` 额外提供源码行号和内联帧；无法解析的帧使用 模块+偏移量 表示 |
| `--with-gsym` | 关闭 | 仅限 Linux。在后台生成缺失的 GSYM 文件，并隐含 `--native-symbols full`；已有的 GSYM 文件无需此选项即可读取 |
| `--native-stack-size <BYTES>` | 引擎默认值 | 原生栈捕获的最大字节数（需要 `--native`、`--native-only` 或 `--perf`；perf 模式下上限为 65528） |
| `--native-max-frames <FRAMES>` | 引擎默认值 | 截断前最多展开的原生帧数（需要 `--native` 或 `--native-only`） |
| `--show-python-runtime` | 关闭 | 在原生模式和 perf 模式下显示 Python 运行时帧（libpython 内部实现） |
| `--no-gc` | 关闭 | 排除垃圾回收帧 |
| `--opcodes` | 关闭 | 在捕获的栈中插入每帧的合成操作码标记（与 `--format stackcollapse` 配合效果最佳） |
| `--show-importlib` | 关闭 | 显示原始的 `_find_and_load_unlocked` 引导调用塔，而不是默认的 `<import foo.bar>` 合成帧。在调试导入机制本身时很有用。请参阅 [操作指南：查找缓慢的导入](how-to.md#how-to-find-slow-imports)。 |
| `--perf` | 关闭 | 仅限 Linux。使用 Linux perf 而不是 Chronon 自带的采样器进行采样：包含 Python、原生和内核栈，仅统计 CPU 时间 |
| `--kernel <BOOL>` | `true` | 仅限 Linux。在 perf 模式下捕获内核栈（需要 `--perf`） |

!!! note "选项之间的交互"

    `--native` 会将原生帧加入 Python 栈。默认情况下，原生模式会过滤掉 libpython 内部实现（求值循环、对象分配器等），以使输出保持聚焦。使用 `--show-python-runtime` 可将其包含进来。

    `--native-only` 完全跳过 Python 检测，不与 `--native` 组合使用。

    在 Linux 上，`functions` 在可用时读取 ELF `.symtab`，否则回退到
    `.dynsym`。它从不加载 DWARF，因此保留可用的 C/C++ 函数名，但省略源码行号和内联帧。

!!! note "Perf 模式"

    `--perf` 通过内核的 perf 事件进行记录，而不是读取目标进程的内存。它在一条 trace 中同时捕获 Python、原生和内核帧，并且只采样 CPU 时间（被阻塞或休眠的线程不会出现）。添加 `--subprocesses` 可将子进程包含在同一条
    trace 中。Python 帧需要目标进程支持 perf：由 Chronon 启动的命令会自动获得 `PYTHONPERFSUPPORT=1`。在 `--pid` 附加模式下，只有目标进程已经以 `-X perf`
    或 `PYTHONPERFSUPPORT=1` 运行时，Python 帧才能被解析；否则 Chronon 会发出警告，并仍然记录它能获取的 perf 栈。所有输出格式均受支持，包括可由
    `chronon replay` 再次处理的二进制输出。在 perf 模式下，唯一适用的栈选项是 `--kernel`、`--native-stack-size` 和
    `--show-python-runtime`；用于调节 Chronon 自带采样器的标志会被拒绝，包括 `--mode`、
    `--blocking`、`--native`、`--native-only`、`--native-all-threads`、
    `--native-symbols`、`--native-max-frames`、
    `--no-gc`、`--no-cache`、`--opcodes`、
    `--show-importlib`、`--control`、
    `--startup-timeout`、`--poll-interval`、`--merge` 和
    `--merge-downsample`。非特权运行通常需要
    `kernel.perf_event_paranoid=-1` 或 CAP_PERFMON；失败也可能源于 perf 环形缓冲区的内存锁定预算 (`kernel.perf_event_mlock_kb`) 或过大的
    `--native-stack-size`。如果只有内核栈被阻止，请使用
    `--kernel false` 重试，以仅获取用户态栈。


`chronon run` 默认选择解释器 ID 0。添加 `--subinterpreters`
可包含其他解释器。同一操作系统线程上的嵌套解释器只产生一个栈和一个样本权重，并用 `<interpreter N>` 标记来标识各自的
Python 栈片段。已释放 GIL 的休眠线程在 wall 模式下仍然可见。

`--subinterpreters` 不能与 `--native-only` 或 `--perf` 组合使用。Perf 使用自己的采样路径，不应用解释器选择。在使用
`--native --native-all-threads` 时，被排除的解释器线程仍可能以原生栈的形式出现；`--subinterpreters` 控制的是包含哪些 Python 帧。

### 输出选项 { #output-options }

关于各输出格式的具体工作流程，请参阅
[概念：输出格式](concepts.md#output-formats)。

| 选项 | 默认值 | 说明 |
|--------|---------|-------------|
| `--format <FORMAT>`, `-f <FORMAT>` | `flamegraph` | 输出格式：`flamegraph`、`binary`、`gecko`、`speedscope`、`chrometrace`、`stackcollapse`、`pprof`、`pyroscope`。可重复指定一次，以将一种本地格式与 Pyroscope 组合。 |
| `--output <FILE>`, `-o <FILE>` | 自动 | 输出文件路径。默认：`profile.<ext>` |
| `--binary-compression <BOOL>` | `true` | 为 `binary` 输出启用或禁用 zstd 压缩 |
| `--gecko-skip-idle` | 关闭 | 在 Gecko 输出中跳过空闲线程 |
| `--full-filenames` | 关闭 | 在输出中显示完整文件路径而不是文件名（在区分不同包中同名文件时很有用） |
| `--label <KEY=VALUE>` | 无 | 为捕获的 profile 附加一个标签。可重复指定多个。 |
| `--label-from-env <[LABEL=]ENV_VAR>` | 无 | 附加一个标签，其值从目标进程的环境中读取。`RANK` 以该变量名作为标签名；`rank=SLURM_PROCID` 则将其重命名。未设置的变量会被跳过。可重复指定多个。 |

Pyroscope 输出默认使用 `http://127.0.0.1:4040`。

| 选项 | 默认值 | 说明 |
|--------|---------|-------------|
| `--pyroscope-base-url <URL>` | `http://127.0.0.1:4040` | 服务器基础 URL；Chronon 会追加推送路径 |
| `--pyroscope-service-name <NAME>` | 自动生成 | 设置 `service_name` 标签 |
| `--pyroscope-label <KEY=VALUE>` | 无 | 添加一个静态标签；可重复指定多个 |
| `--pyroscope-label-from-env <[LABEL=]ENV_VAR>` | 无 | 从目标环境中读取一个标签；可重复指定多个 |
| `--pyroscope-tenant-id <TENANT>` | 无 | 设置 `X-Scope-OrgID` 租户请求头 |
| `--pyroscope-basic-auth <USER:PASSWORD>` | 无 | 使用 HTTP 基本认证 |
| `--pyroscope-bearer-token <TOKEN>` | 无 | 使用 bearer token 认证 |
| `--pyroscope-header <KEY=VALUE>` | 无 | 添加一个 HTTP 请求头；可重复指定多个 |
| `--pyroscope-upload-interval <DURATION>` | `10s` | 设置 pprof 上传窗口的间隔 |
| `--pyroscope-upload-timeout <DURATION>` | `10s` | 设置 HTTP 上传超时 |
| `--pyroscope-queue-size <N>` | `6` | 限制排队的上传窗口数量；队列满时丢弃最旧的窗口 |
| `--pyroscope-max-retries <N>` | `3` | 设置每个窗口的上传重试次数 |

建议优先使用下文记录的认证环境变量，以免密钥出现在进程列表中。

!!! tip "先选择输出格式，再调整采样设置"

    首先选定使用方的工作流程（`flamegraph`、Gecko、Speedscope 或二进制捕获）。然后针对该工作流程调整 `--rate`、`--duration` 和模式。


### 捕获元数据 { #capture-metadata }

每个 profile 都会记录捕获时间戳、主机、用户、pid 和命令行。记录的用户是**目标**进程的所有者，因此提权捕获和跨用户捕获会标识出被分析的用户。当无法解析所有者时，该字段留空。`--label` 和
`--label-from-env` 在此基础上添加任意键值标签；重复的键保留最后一个值。

标签按进程存储，因此合并来自不同 rank 的捕获时，每个捕获仍可区分：

```bash
chronon run --label rank=0 -f binary -o rank0.chronon -- python train.py
chronon run --label rank=1 -f binary -o rank1.chronon -- python train.py
chronon replay --merge rank0.chronon rank1.chronon -f binary -o merged.chronon
```

元数据在 `chronon replay` 和 `chronon replay --merge` 中完整往返保留，并且
`chronon replay` 会在 profile 头部打印它。二进制格式会完整持久化元数据；其他格式则在其 schema 允许的位置展示元数据（flamegraph
副标题、Gecko `meta`、Speedscope 元数据以及 Perfetto 注解）。
Python API 通过 `Profile.host`、`.user`、`.command_line`、`.labels`、
`.processes` 和 `.profiler_version` 暴露元数据。

### 子进程选项 { #subprocess-options }

关于递归子进程行为和输出命名，请参阅
[操作指南：分析子进程](how-to.md#how-to-profile-subprocesses)。

| 选项 | 默认值 | 说明 |
|--------|---------|-------------|
| `--subprocesses` | 关闭 | 跟踪并分析目标之下的整个进程树，包括通过非 Python 启动器启动的 Python 进程。普通采样为每个子进程写出一个输出；perf 模式将子进程样本包含在同一个输出中。 |
| `--merge` | 关闭 | 将子进程树合并为一个最终 profile（需要 `--subprocesses`） |
| `--merge-downsample <N>` | 关闭 | 在合并输出中，每个进程每 N 个逻辑样本保留一个（需要 `--merge`） |
| `--poll-interval <DURATION>` | `500ms` | 扫描新子进程的频率。接受单位后缀（`500ms`、`1s`）；不带单位的数字表示毫秒。 |
| `--startup-timeout <DURATION>` | `500ms` | 轮询等待目标的 Python 运行时变为可发现状态的时长。接受单位后缀；不带单位的数字表示毫秒。 |
| `--startup-method <METHOD>` | — | 为兼容性而接受，但会被忽略；启动时总是轮询 Python 是否就绪 |


### 控制通道选项 { #control-channel-options }

关于长时间运行的分析会话的运行时控制，请参阅
[操作指南：使用控制通道](how-to.md#how-to-use-the-control-channel-for-runtime-commands)
和 [概念：运行时控制通道](concepts.md#runtime-control-channel)。

| 选项 | 默认值 | 说明 |
|--------|---------|-------------|
| `--control <SPEC>` | 关闭 | 运行时控制通道：`fifo:<path>` 或 `unix:<path>` |

控制通道允许外部进程向正在运行的分析会话发送命令，而无需停止数据收集。支持两种传输类型：

- **`fifo:<path>`**；创建一个命名管道 (FIFO)，用于“即发即弃”
  的命令。向管道写入命令；Chronon 读取并执行它。不会返回任何响应。
- **`unix:<path>`**；创建一个 Unix 域套接字，用于请求/响应交互。发送一条命令；接收一行结构化回复（`ok <command> [detail]` 或 `err <command> <message>`）。

支持的命令：

| 命令 | 说明 |
|---------|-------------|
| `snapshot` | 将当前数据以带序号的文件名刷写到磁盘，并继续分析。在 `--subprocesses --merge` 下，会分发给所有后代进程并生成一个合并后的快照。 |
| `stop` | 优雅地停止分析 |
| `enable` | 恢复样本收集（在先前执行 `disable` 之后） |
| `disable` | 暂停样本收集；分析继续进行，但样本会被丢弃 |

使用 `--subprocesses` 时，`snapshot`、`enable` 和 `disable` 也作用于工作进程的性能分析器。在暂停期间附加的工作进程，启动时样本收集处于禁用状态。回复中包含 `+N subprocess`，表示确认了该命令的工作进程数；如果有任何工作进程无法访问，则包含 `incomplete` 详情。`stop`
会结束会话并关闭所有工作进程性能分析器。


### 诊断选项 { #diagnostic-options }

| 选项 | 默认值 | 说明 |
|--------|---------|-------------|
| `--show-stats` | 关闭 | 分析结束后显示详细的错误统计信息 |
| `--stats-format <FORMAT>` | `text` | `--show-stats` 的格式：`text` 或机器可读的 `json` |
| `--quiet`, `-q` | 关闭 | 抑制进度、状态和摘要输出，仅打印警告和错误。优先级高于 `--show-stats`。设置 `--subprocesses` 时会传递给子进程性能分析器。 |

帧指针回退计数器报告的是成功的恢复步骤，而不是失败的样本。其原因细分可指出缺失的模块或不可用的展开元数据。原生展开问题单独报告；Framehop 不会将终止性的帧指针错误与回退原因配对。

在脚本和 CI 中请使用 `--quiet`：状态行、每个子进程的附加提示信息以及最终摘要都会消失，只保留警告和错误。请传入 `-o`，以便你预先知道输出路径。


### 示例 { #examples }

=== "延迟排查"

    ```bash
    chronon run --pid 12345 --mode wall --duration 60 --format gecko -o latency.gecko.json
    ```

=== "阻塞系统调用排查"

    ```bash
    chronon run --pid 12345 --syscalls --duration 30 --format gecko -o blocked.gecko.json
    ```

=== "CPU 热点排查"

    ```bash
    chronon run --pid 12345 --mode cpu --duration 30 --format flamegraph -o cpu.svg
    ```

=== "崩溃 / 事后分析"

    ```bash
    chronon dump --core /tmp/core.12345 --native --lib-method auto
    ```

```bash
# Basic: profile a data pipeline, generate flamegraph
chronon run -- python3 pipeline.py

# Attach to a running Jupyter kernel for 60 seconds
chronon run --pid 12345 --duration 60

# CPU mode with hybrid stacks, output to Firefox Profiler
chronon run --pid 12345 --mode cpu --native --format gecko -o profile.gecko.json

# Profile at 10k samples/sec per captured thread for 30 seconds
chronon run --pid 12345 --rate 10k --duration 30

# Profile a module with arguments
chronon run -- python3 -m mypackage.etl --config pipeline.yaml

# Profile all subprocesses in a parallel ETL
chronon run --subprocesses -- python3 parallel_etl.py

# Profile a native binary
chronon run --native-only -- /usr/bin/myapp arg1 arg2

# GIL contention analysis on a training loop
chronon run --pid 12345 --mode gil --duration 60 --format gecko -o gil.gecko.json

# FIFO control channel (fire-and-forget commands)
chronon run --control fifo:/tmp/chronon-ctl -- python3 app.py
echo snapshot > /tmp/chronon-ctl
echo stop > /tmp/chronon-ctl

# Unix socket control channel (request/response)
chronon run --control unix:/tmp/chronon.sock -- python3 app.py
printf 'snapshot\n' | socat - UNIX-CONNECT:/tmp/chronon.sock
# => ok snapshot /tmp/profile.001.svg
printf 'stop\n' | socat - UNIX-CONNECT:/tmp/chronon.sock
# => ok stop
```


---


## `chronon dump` { #chronon-dump }

从运行中的进程或 core 文件捕获单次栈跟踪。Python 栈转储总是包含所有解释器。

```
chronon dump <PID> [OPTIONS]
chronon dump --pid <PID> [OPTIONS]
chronon dump --core <FILE> [OPTIONS]
```

### 目标选择 { #target-selection_1 }

以下选项必须指定其一：

| 选项 | 说明 |
|--------|-------------|
| `<PID>` | 要转储的进程 ID，位置参数简写形式 |
| `--pid <PID>`, `-p <PID>` | 要转储的进程 ID（等价于位置参数 `<PID>`） |
| `--core <FILE>`, `-c <FILE>` | 要分析的 core 文件（仅限 Linux） |


### 显示选项 { #display-options }

| 选项 | 默认值 | 说明 |
|--------|---------|-------------|
| `--locals[=MODE]` | 关闭 | 显示函数帧的局部变量和参数；对于顶层模块帧，在 `Globals:` 下显示模块全局变量。`--locals` 和 `--locals=normal` 输出面向用户的值，并将用户对象展开为其属性；`--locals=verbose` 还会显示 dunder 和 slot 簿记信息。 |
| `--native` | 关闭 | 包含原生 (C/C++/Rust) 帧 |
| `--native-only` | 关闭 | 只转储原生栈，跳过 Python 检测 |
| `--native-all-threads` | 关闭 | 采样所有操作系统线程，而不仅是 Python 线程（需要 `--native` 或 `--native-only`） |
| `--native-symbols <LEVEL>` | `full` | 原生符号详细程度：ELF 导出的 `dynsym`、所有可用的 `functions`，或完整调试信息 `full`；无法解析的帧使用 模块+偏移量 表示 |
| `--with-gsym` | 关闭 | 仅限 Linux。在后台生成缺失的 GSYM 文件，并隐含 `--native-symbols full`；已有的 GSYM 文件无需此选项即可读取 |
| `--native-stack-size <BYTES>` | 引擎默认值 | 原生栈捕获的最大字节数（需要 `--native` 或 `--native-only`；最大 16 MiB） |
| `--native-max-frames <FRAMES>` | 引擎默认值 | 截断前最多展开的原生帧数（需要 `--native` 或 `--native-only`） |
| `--show-python-runtime` | 关闭 | 在原生模式下显示 Python 运行时帧（libpython 内部实现） |
| `--no-gc` | 关闭 | 排除垃圾回收帧 |
| `--no-source` | 关闭 | 不在帧旁显示源码上下文 |
| `--source-context <LINES>` | `0` | 在当前行前后显示的源码行数（`0` = 仅显示当前行） |
| `--opcodes` | 关闭 | 显示 Python 帧的字节码操作码 |
| `--syscalls` | 关闭 | 显示每个线程阻塞所在的 Linux 系统调用，并尽可能解析资源和路径。仅适用于运行中的进程。 |
| `--show-importlib` | 关闭 | 显示原始的 `_find_and_load_unlocked` 引导调用塔，而不是默认的 `<import foo.bar>` 合成帧。 |
| `--blocking` | 关闭 | 在转储期间挂起线程，以获得一致的快照 |

`--syscalls` 读取 `/proc` 下运行中线程的快照。描述符目标来自 `/proc/<tid>/fd`，而路径名参数需要访问
`/proc/<pid>/mem`。解码是尽力而为的：如果某个参数无法读取，
Chronon 仍会打印系统调用名以及它能解析的任何参数。这些查找与系统调用快照并非原子操作，因此如果目标进程同时替换了某个描述符或路径名，显示的资源可能出现竞态。系统调用快照在栈收集之后立即获取，并假定目标进程与 Chronon 二进制程序使用相同的 Linux 系统调用 ABI。


### 子进程选项 { #subprocess-options_1 }

| 选项 | 默认值 | 说明 |
|--------|---------|-------------|
| `--subprocesses` | 关闭 | 同时转储 `--pid` 的每个后代进程，每个进程一份栈转储。默认只转储 Python 后代进程；与 `--native` 或 `--native-only` 组合可包含非 Python 进程。不能与 `--core` 组合使用。 |

转储是单次瞬时快照，因此 `--subprocesses` 只遍历一次目标的进程树（不轮询），并输出一行 `Subprocess dump:`
摘要，报告有多少后代进程被转储、被跳过（已消失或不是 Python 进程），以及附加失败。

每个被转储后代进程的头部以灰色显示其谱系。同级进程按 PID 排序，其子树保持在一起：

```text
● Stack dump for PID 63204 (child 5/10 of 63202; 1/2 of 63201; …; 1/1 of 62199)
```

谱系从直接父进程开始，到所请求的 PID 结束。对于较深的进程树，Chronon 显示最近的两层关系和根关系。非 Python 中间进程即使自身的栈被跳过，仍会出现在谱系中。

由于在 `--subprocesses` 下 `--pid` 目标被视为树根，它本身可能是一个非 Python 进程（shell 包装脚本、监管进程、启动器）；Chronon 会打印一行警告，并继续扫描现有的 Python 后代进程。使用 `--native` 或
`--native-only` 时，根进程会像其他任何非 Python
进程一样以原生方式转储。


### Core 文件选项 { #core-file-options }

关于 core dump 的设置与故障排除，请参阅
[操作指南：分析 core dump](how-to.md#how-to-analyze-a-core-dump)。

| 选项 | 默认值 | 说明 |
|--------|---------|-------------|
| `--lib-method <METHOD>` | `auto` | 库发现方法：`auto`、`rendezvous`、`nt-file` |


### 输出 { #output }

dump 命令将结果打印到 stdout。对于每个线程，它显示：

- 线程 ID 和状态徽标（GIL、CPU、ERR、WAIT、IDLE）
- 完整的调用栈，包含函数名、文件名和行号
- 每个帧周围带行号的源码上下文（除非使用 `--no-source`）
- 帧块之间以空行分隔
- 函数局部变量/参数以及顶层模块全局变量（使用 `--locals` 时）
- Python 帧的字节码操作码（使用 `--opcodes` 时）
- 阻塞的系统调用及解析出的资源（使用 `--syscalls` 时，仅限 Linux）


### 示例 { #examples_1 }

```bash
# Quick snapshot of a running process
chronon dump --pid 12345

# Show local variables and arguments for each frame
chronon dump --pid 12345 --locals

# Same, but include interpreter bookkeeping attributes (dunders, slots)
chronon dump --pid 12345 --locals=verbose

# With native frames
chronon dump --pid 12345 --native

# Native frames including libpython internals
chronon dump --pid 12345 --native --show-python-runtime

# Without source context (compact output)
chronon dump --pid 12345 --no-source

# Show more source context around each frame
chronon dump --pid 12345 --source-context 4

# Show bytecode opcodes in frame headers
chronon dump --pid 12345 --opcodes

# Show where threads are blocked in the kernel
chronon dump --pid 12345 --syscalls

# Dump the process and all its descendants (Python children only)
chronon dump --pid 12345 --subprocesses

# Dump the whole process tree, including non-Python children
chronon dump --pid 12345 --subprocesses --native-only

# Analyze a core dump
chronon dump --core /tmp/core.12345

# Core dump with hybrid stacks
chronon dump --core /tmp/core.12345 --native

# Core dump with local variables
chronon dump --core /tmp/core.12345 --locals

# Core dump with specific library discovery
chronon dump --core /tmp/core.12345 --lib-method nt-file
```


---


## `chronon replay` { #chronon-replay }

将二进制 profile 重放为另一种输出格式。这样你可以使用 `--format binary`（最快、开销最低）捕获一次，之后无需重新分析即可生成多种可视化结果。

```
chronon replay <INPUT> [OPTIONS]
```


### 选项 { #options }

| 选项 | 默认值 | 说明 |
|--------|---------|-------------|
| `--format <FORMAT>`, `-f <FORMAT>` | `flamegraph` | 输出格式：`flamegraph`、`binary`、`gecko`、`speedscope`、`chrometrace`、`stackcollapse`、`pprof` |
| `--output <FILE>`, `-o <FILE>` | 自动 | 输出文件路径 |
| `--binary-compression <BOOL>` | `true` | 为二进制输出（包括合并输出）启用或禁用 zstd |
| `--opcodes` | 关闭 | 在重放输出中插入每帧的合成操作码标记（要求原始 profile 是使用 `--opcodes` 捕获的） |
| `--full-filenames` | 关闭 | 在输出中显示完整文件路径而不是文件名 |
| `--hide-importlib` | 关闭 | 从重放输出中去除 importlib 引导帧。当二进制文件是使用 `--show-importlib` 捕获时很有用；在默认捕获下，引导帧已被移除，此标志不起作用。 |
| `--merge` | 关闭 | 将多个输入 profile 合并为一个输出；`binary`、`gecko`、`speedscope`、`chrometrace` 和 `pprof` 支持此功能 |
| `--merge-downsample <N>` | 关闭 | 合并时每个进程每 N 个逻辑样本保留一个 |

!!! note "进度与中间文件"

    重放进度写入 **stderr**，因此将 stdout 重定向到文件的管道（例如 `chronon replay profile.bin -f stackcollapse > out.folded`）不会被进度条输出破坏。

    `gecko` 和 `speedscope` 重放在将记录流式写入磁盘时，可能会在输出文件旁创建一个临时的 `.d/`
    附属目录。重放完成后，该目录会被自动清理。


### 示例 { #examples_2 }

```bash
# Replay a binary profile as a flamegraph
chronon replay profile.bin -o profile.svg

# Replay to Firefox Profiler format
chronon replay profile.bin --format gecko -o profile.gecko.json

# Replay to Speedscope format
chronon replay profile.bin --format speedscope -o profile.speedscope.json

# Replay to standard pprof format
chronon replay profile.bin --format pprof -o profile.pb.gz

# Merge subprocess spools into another binary profile
chronon replay profile.*.bin --merge --format binary -o merged.bin

# Replay as collapsed stacks with synthetic opcode frames
chronon replay profile.bin --format stackcollapse --opcodes -o profile.folded
```


---


## 环境变量 { #environment-variables }

| 变量 | 说明 |
|----------|-------------|
| `RUST_LOG` | 日志级别：`error`、`warn`、`info`、`debug`、`trace` |
| `DEBUGINFOD_URLS` | 以空格分隔的 debuginfod 服务器 URL 列表，用于符号解析 |
| `CHRONON_DEBUG_DIRS` | 以冒号分隔的根目录，用于搜索 GSYM 附属文件和 `.build-id` 调试文件 |
| `CHRONON_DEBUGINFOD_CACHE_DIR` | 用于缓存已下载 debuginfod 文件的目录 |
| `CHRONON_GSYM_CACHE_DIR` | 覆盖生成的 GSYM 缓存根目录（默认：XDG 缓存目录） |
| `CHRONON_WITH_GSYM` | 设为 `true` 可在后台生成缺失的 GSYM 文件；已有文件无论如何都会被读取 |
| `CHRONON_MEMORY_READER` | Linux 进程内存读取器：`process-vm-readv`（默认）或 `proc-mem`。参见[下文](#memory-reader) |
| `CHRONON_PYROSCOPE_BASIC_AUTH` | Pyroscope 凭据，格式为 `USER:PASSWORD` |
| `CHRONON_PYROSCOPE_BEARER_TOKEN` | Pyroscope bearer token |

### 内存读取器 { #memory-reader }

Chronon 使用 `process_vm_readv` 读取目标进程的内存，它能将许多分散的读取合并到一次系统调用中。在 hugepage 几乎耗尽的机器上，该系统调用可能使内核从目标进程 fork 出的子进程那里收回一个共享页，而不是将其拆分，从而杀死该子进程。通过
`/proc/<pid>/mem` 读取可以避免这一问题。

如果你遇到这种崩溃，或者正在 hugepage 压力下进行分析，请设置 `CHRONON_MEMORY_READER=proc-mem`。它不是默认值，因为 procfs 路径对每个区域发起一次读取，而不进行合并，这可能更慢，并且尚未经过测量。

如果内核根本不提供 `process_vm_readv`，Chronon 会自动回退到
`proc-mem`。

## 另请参阅 { #see-also }

- [教程](tutorial.md)
- [操作指南](how-to.md)
- [概念](concepts.md)
