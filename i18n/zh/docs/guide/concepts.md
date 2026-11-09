# 概念 { #concepts }

本页提供背景知识，帮助你理解文档的其余部分。本页解释 Chronon 各项功能背后的思路。本页不是教程（参见 [教程](tutorial.md)），也不是参考手册（参见 [CLI 参考](cli-reference.md)）。


---


## 采样分析 (sampling profiling) { #sampling-profiling }

采样分析通过定期捕获调用栈快照来描绘程序的行为。性能分析器不对每次函数调用和返回进行插桩，而是按固定间隔读取调用栈，记录当前正在运行的代码。

这种方法基于一个简单的原理：耗时较多的函数会频繁出现在采集到的样本中。在一次分析会话中采集数千个样本后，Chronon 就能对时间花在何处做出准确的统计估计。采集的样本越多，估计就越精确。

采样的主要优点是不需要目标进程配合。无需添加装饰器，无需引入任何模块，也无需编写配置文件。只要把 Chronon 指向一个进程，就能得到结果。因此，在修改应用程序不现实或有风险的生产系统中，采样分析非常实用。


## 分析模式与线程状态 { #profiling-modes-and-thread-state }

Chronon 支持五种分析模式，用于控制记录哪些样本。每种模式根据样本被捕获时的线程状态过滤样本，从而回答关于程序行为的不同问题。

默认模式是 `wall`，适用于大多数情况。其他模式是专用工具；当你有具体的假设需要验证时再使用它们。

### 挂钟 (wall-clock) 模式 { #wall-clock-mode }

挂钟模式 (`--mode wall`) 记录所有样本，与线程状态无关。无论线程正在执行 Python 代码、阻塞在 I/O 上、等待锁，还是处于睡眠状态，样本都会被记录。生成的分析结果显示挂钟时间花在何处，包括等待所花的时间。

假设一个程序先获取数据（阻塞 I/O），再对数据进行转换（CPU 工作）。在 wall 模式下，带有 2 秒睡眠的 `fetch_data` 占据分析结果的主要部分（约 97%），因为挂钟模式测量的是经过时间，而不是 CPU
时间。这一结果是准确的：如果你关心端到端延迟，等待确实占了其中的大部分。

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/modes_wall.svg"
          aria-label="Wall 模式 flamegraph">
    <img src="../../images/modes_wall.svg" alt="Wall 模式 flamegraph" />
  </object>
  <div class="caption">Wall 模式 - 悬停查看详情，点击缩放，Ctrl+F 搜索</div>
</div>

### CPU 模式 { #cpu-mode }

CPU 模式 (`--mode cpu`) 仅在线程正在 CPU 核心上执行时记录样本。线程处于睡眠、阻塞在 I/O 上或等待时采集的样本会被丢弃。

对于同一个先获取后转换的程序，CPU 模式下的结果完全相反：
`fetch_data` 完全消失（睡眠使线程离开 CPU），
`transform` 占 CPU 样本的 100%。样本总数大幅下降，这反映出线程只在运行时间的一小部分内处于 CPU 上。

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/modes_cpu.svg"
          aria-label="CPU 模式 flamegraph">
    <img src="../../images/modes_cpu.svg" alt="CPU 模式 flamegraph" />
  </object>
  <div class="caption">CPU 模式 - 悬停查看详情，点击缩放，Ctrl+F 搜索</div>
</div>

### 比较 wall 与 CPU 分析结果 { #comparing-wall-and-cpu-profiles }

如果一个函数在 wall 和 CPU 分析结果中**都**很突出，它就是真正的计算热点。请优化算法或代码。

如果一个函数在 **wall 中突出但在 CPU 中不存在**，它就是 I/O 密集型的。它的大部分时间都在等待。CPU 优化没有帮助；请考虑使用异步 I/O、连接池、缓存，或减少等待时间。

### GIL 模式 { #gil-mode }

GIL 模式 (`--mode gil`) 仅在线程持有
Python 的全局解释器锁 (GIL) 时记录样本。执行 Python 字节码时会持有 GIL。当 Python 调用 C 扩展时，GIL 通常会在 C 计算期间被释放。

在多线程程序中，GIL 模式可以揭示哪些代码阻止了其他线程运行 Python 字节码。由于同一时刻只有一个线程能持有
GIL，在 GIL 模式分析结果中占主导的函数正在独占解释器。

假设一个程序执行 NumPy 线性代数运算（在 BLAS 调用期间释放 GIL），同时运行一个纯 Python 聚合循环（持有 GIL）：

| 函数 | CPU 模式 | GIL 模式 |
|----------|----------|----------|
| `matrix_multiply` (NumPy) | **~80%** | **~1%** |
| `python_aggregation`（纯 Python） | **~20%** | **~99%** |

`matrix_multiply` 在 GIL 模式下几乎消失。尽管它使用了约 80%
的 CPU 时间，NumPy 在实际 BLAS 计算期间会释放 GIL。
`python_aggregation` 在几乎整个执行过程中都持有 GIL，阻塞了所有其他 Python 线程。

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/gil_cpu.svg"
          aria-label="GIL 演示的 CPU 模式 flamegraph">
    <img src="../../images/gil_cpu.svg" alt="GIL 演示的 CPU 模式 flamegraph" />
  </object>
  <div class="caption">CPU 模式 - 悬停查看详情，点击缩放，Ctrl+F 搜索</div>
</div>

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/gil_gil.svg"
          aria-label="GIL 模式 flamegraph">
    <img src="../../images/gil_gil.svg" alt="GIL 模式 flamegraph" />
  </object>
  <div class="caption">GIL 模式 - 悬停查看详情，点击缩放，Ctrl+F 搜索</div>
</div>

### All 模式 { #all-mode }

All 模式 (`--mode all`) 捕获所有样本（与 wall 模式相同），并附加每个线程状态的详细元数据：GIL 持有者、CPU 状态、空闲状态以及垃圾回收活动。这些额外数据在使用 Gecko (Firefox Profiler) 输出格式时尤其有用，该格式将状态转换显示为时间线标记。

!!! note "注意"

    `--format gecko` 要求使用默认的 `--mode wall`（或完全不指定 `--mode`
    参数）。Chronon 在内部以完整的 `all` 模式捕获线程状态，以便 Firefox Profiler 能够呈现 GIL/CPU/空闲状态的转换。如果显式传入非 wall 的 `--mode` 并同时使用 `--format gecko`，该命令会被拒绝并给出诊断信息；如果你需要按 CPU/GIL/异常进行过滤，请选择其他格式。

### 异常模式 { #exception-mode }

异常模式 (`--mode exception`) 仅在线程有活动异常时记录样本。此模式需要 **Python 3.15**。

当异常正在沿调用栈向上传播时（在 `raise` 之后、被捕获之前），或代码正在 `except` 块内执行时，样本会被记录。只有当异常正在通过 `finally` 块传播时，才会捕获 `finally` 块。
### 选择模式 { #choosing-a-mode }

| 你要回答的问题 | 模式 |
|------------------------|------|
| 我的程序把时间花在哪里？ | `wall`（默认） |
| 实际占用 CPU 的是什么？ | `cpu` |
| 是什么持有 GIL 并阻塞了其他线程？ | `gil` |
| 我需要带有完整线程元数据的全貌 | `all` |
| 异常在哪里开销最大？ | `exception` |
| 我在分析结果中看到撕裂栈 | 添加 `--blocking` |

请从 `wall` 开始。它回答范围最广的问题，并且适用于所有情况。当你有具体的假设需要验证时，再切换到专用模式：
“这个函数是 I/O 密集型还是 CPU 密集型？”（比较 wall 与 cpu），或“这个 C 扩展是否释放了 GIL？”（比较 cpu 与 gil）。


## flamegraph { #flamegraphs }

flamegraph 是对采样调用栈的可视化。每个矩形代表一个函数。**宽度**与该函数出现在栈上的样本数成正比；越宽表示耗时越多。

矩形垂直堆叠以显示调用链：最底部的矩形是入口点 (`<module>`)，其上方的每个矩形都是由下方函数调用的函数。图的**顶部边缘**显示每次采样时正在直接执行的函数；这些就是热点。

- **顶部的宽矩形：** 直接消耗大量 CPU
  时间的函数。它们是首先需要优化的对象。
- **较低位置的宽矩形：** 这些函数本身可能开销不大，但调用了开销大的代码。沿栈向上查找真正的热点。
- **窄“塔”：** 不消耗太多总时间的深层调用链。通常不值得调查。

flamegraph 是交互式的：

- **悬停**可查看函数名、文件、行号、样本数和百分比。
- **点击**可放大子树（点击底部条可缩小）。
- **搜索**函数名可过滤匹配的帧。

对于大多数性能调查，flamegraph 是最好的起点。它不需要额外工具，生成的独立文件可以与同事共享，并能直观地展示时间花在何处。


## 输出格式 { #output-formats }

Chronon 支持八种输出格式。每种格式服务于不同的分析工作流。

### Flamegraph { #flamegraph }

默认格式。一个独立的交互式 SVG，可在任何
Web 浏览器中打开。最适合初步发现热点和共享结果。

### Gecko (Firefox Profiler) { #gecko-firefox-profiler }

供 [Firefox Profiler](https://profiler.firefox.com/) 使用的 JSON 输出。提供显示行为随时间变化的时间线视图、带有每个函数统计信息的调用树、带有过滤工具的 flamegraph，以及显示 GIL/CPU/GC 状态转换的标记图表。最适合理解行为随时间的变化以及多线程代码中的 GIL 争用。

### Speedscope { #speedscope }

供 [Speedscope](https://www.speedscope.app/) 使用的 JSON 输出。提供
Time Order（按时间顺序）、Left Heavy（分组栈）和 Sandwich
（某个函数的调用者 + 被调用者）视图。当你需要 Sandwich
视图或偏好 Speedscope 的界面时最为适用。

### 二进制 { #binary }

紧凑的二进制格式，可选 zstd 压缩。无法直接查看；其设计目标是以最小的性能分析器开销高效捕获。最适合生产环境，以及归档分析结果以便日后分析。之后可使用 `chronon replay` 回放，将其转换为任何可查看的格式。

### Perfetto trace { #perfetto-trace }

供 [Perfetto](https://ui.perfetto.dev/) 使用的流式 protobuf 输出。它将样本呈现为可拖动浏览的切片时间线。当你想检查线程之间的时序关系，或在 Perfetto 中将 Chronon
样本与其他数据结合时，此格式非常有用。

### Stackcollapse { #stackcollapse }

纯文本“折叠栈”(collapsed stacks) 格式，供 Brendan Gregg 的
[FlameGraph 工具链](https://github.com/brendangregg/FlameGraph) 及类似工具使用。每行是一个以分号分隔的栈，后跟样本数。适合通过管道传给自定义分析脚本，或供期望这种事实标准交换格式的工具使用。

### pprof { #pprof }

标准的 gzip 压缩 pprof protobuf 输出，供 `go tool pprof`、Grafana
及其他兼容 pprof 的工具使用。Chronon 在采样时聚合相同的栈，因此内存占用取决于唯一帧和栈的数量，而不是样本数。分析结果同时记录精确的样本数和以纳秒为单位的采样时间，并为每个已符号化的帧包含源文件和行号。

### Pyroscope { #pyroscope }

在捕获期间将有界的 pprof 窗口流式发送到 Grafana Pyroscope 服务器。最适合本地文件不是主要产物的持续或集中式分析。重复使用 `--format` 可将其与一种本地输出配对，例如
`-f flamegraph -f pyroscope`，而无需对目标采样两次。

### 选择格式 { #choosing-a-format }

| 场景 | 格式 |
|-----------|--------|
| 初次查看性能问题 | `flamegraph` |
| 与同事共享结果 | `flamegraph` |
| 理解行为随时间的变化 | `gecko` |
| 多线程代码中的 GIL 争用 | `gecko` |
| 特定函数的调用者和被调用者 | `speedscope` |
| 生产环境捕获，最小开销 | `binary` |
| 检查时间线或与其他 Perfetto 数据结合 | `chrometrace` |
| 自定义脚本或 FlameGraph 工具链管道 | `stackcollapse` |
| 现有的 pprof 分析管道 | `pprof` |
| 持续或集中式分析 | `pyroscope` |

如有疑问，请使用默认的 `flamegraph`。它适用于所有场景，且不需要额外工具。


## 原生栈展开 (native stack unwinding) { #native-stack-unwinding }

默认情况下，Chronon 只捕获 Python 帧。当 Python 函数调用 C 扩展时，在 C 代码中花费的时间会归属于发起调用的 Python 函数。这通常就足够了。

当你需要查看 C 扩展**内部**时，Chronon 可以捕获**混合栈** (hybrid stacks)，在单个统一的跟踪中交错显示 Python 帧和原生 (C/C++/Rust) 帧。使用 `--native` 时，每个样本同时捕获
C 层调用栈（使用 DWARF 展开）和 Python 帧链，然后将二者合并。性能分析器识别 Python 字节码求值循环在原生栈中的位置，并将这些帧替换为对应的 Python 帧。

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/native_python_only.svg"
          aria-label="仅 Python flamegraph">
    <img src="../../images/native_python_only.svg" alt="仅 Python flamegraph" />
  </object>
  <div class="caption">仅 Python - 悬停查看详情，点击缩放，Ctrl+F 搜索</div>
</div>

<div class="flamegraph-embed flamegraph-embed--scrollable">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/native_hybrid.svg"
          aria-label="显示 Python 帧和原生帧的混合 flamegraph">
    <img src="../../images/native_hybrid.svg" alt="显示 Python 帧和原生帧的混合 flamegraph" />
  </object>
  <div class="caption">混合模式 - 悬停查看详情，点击缩放，Ctrl+F 搜索</div>
</div>

在以下情况下，混合栈很有价值：flamegraph 显示某个 Python 函数消耗大量时间，但你怀疑真正的工作在它调用的 C
扩展中；你想了解某个特定 C 扩展的性能特征；或者你正在调查 Python 解释器本身的开销。

代价是原生展开会为每个样本增加开销（寄存器捕获、DWARF 解析、符号解析）。对于纯 Python
分析，默认的仅 Python 模式速度更快，输出也更简洁。

有关实现细节，请参见
[内部原理：原生栈展开](../internals/native-unwinding.md) 和
[内部原理：混合合并](../internals/hybrid-merging.md)。


## 局部变量检查 { #local-variable-inspection }

`chronon dump --locals` 参数会在栈转储中附加每个 Python 帧的局部变量和函数参数的值。这些值直接从远程内存读取，不会在目标中执行任何代码，因此可安全地用于生产进程和核心转储。

大型或深层嵌套的对象会被自动截断，循环引用会被检测并标注。此功能同时适用于运行中的进程和核心转储。


## 阻塞与非阻塞采样 { #blocking-vs-non-blocking-sampling }

默认情况下，Chronon 以非阻塞模式采样。这使目标的开销非常低，但偶尔会产生**撕裂栈** (torn stacks)：当线程在读取过程中改变栈状态时出现的不一致帧链。

阻塞模式 (`--blocking`) 在每次采样时挂起线程，读取栈，然后恢复线程。这会消除撕裂栈，但会增加运行时的减速，并且通常会减少每秒采集的样本数。

请先使用 `--show-stats`。如果 `Incomplete walk` 错误很少，就保持默认的非阻塞模式。如果这类错误对你的工作负载影响显著，请切换到阻塞模式，并使用适中的速率（`--rate 1k` 或更低）。

有关撕裂栈和挂起机制的实现细节，请参见
[内部原理：阻塞与非阻塞](../internals/blocking-mode.md)。


## 子进程编排 { #subprocess-orchestration }

对于普通采样，`--subprocesses` 会运行一个监控循环，用于发现后代进程的 PID，并为符合条件的进程启动子进程性能分析器实例。子进程性能分析器继承父进程的捕获选项，并写入单独的输出文件。

在 `--perf` 模式下，子进程分析改用 perf 的子进程继承机制，因此子进程的样本会包含在根输出中。

对于普通采样，每个子进程都有自己的输出文件。文件名由父进程的输出路径派生，在扩展名之前插入子进程的 PID
（例如 `profile.svg` 变为 `profile.45678.svg`）。

`--poll-interval` 参数控制 Chronon 检查新子进程的频率。默认值为 500 ms。较小的值能更快发现子进程，但会消耗更多资源。

分析完成后，Chronon 向所有子进程性能分析器实例发送 `SIGINT`，并最多等待 30 秒，让它们完成输出的写入。

有关完整的实现细节，请参见
[内部原理：子进程跟踪](../internals/subprocess-tracking.md)。


## 核心转储分析 { #core-dump-analysis }

当 Python 进程崩溃时，操作系统可以写入一个**核心转储** (core dump)：进程在崩溃时刻的内存快照。
Chronon 可以读取核心转储并提取完整的 Python 栈跟踪，从而无需运行中的进程即可进行事后调试。此功能
**仅在 Linux 上**可用。

核心转储和运行中的进程使用相同的代码路径。如果 Chronon
能够分析某个运行中的进程，它就能分析同一
Python 版本产生的核心转储。

为了解析核心转储中的符号，Chronon 必须找到进程崩溃时已加载的共享库。`--lib-method` 参数控制库的发现方式：

- **Rendezvous**：使用动态链接器的 `r_debug` 结构查找已加载的库。在大多数情况下都有效。
- **NT_FILE**：从核心文件中读取 `NT_FILE` 注释，该注释列出了内存映射的文件。在 rendezvous 失败时作为后备方案。
- **Auto**：尝试两种方法（默认）。

有关核心文件解析、内存映射和符号发现的详细内部原理，请参见 [内部原理：核心转储](../internals/core-dumps.md)。


## Python 版本兼容性 { #python-version-compatibility }

| Python 版本 | 标准版 | 自由线程构建版 |
|----------------|----------|---------------|
| 3.12           | 仅限打过补丁的构建 | 不适用    |
| 3.13           | 是      | 是           |
| 3.14           | 是      | 是           |
| 3.15          | 是      | 是           |

Chronon 依赖 CPython 的运行时调试偏移表。上游 CPython 3.12
没有发布 Chronon 所需的完整表，因此只有经过 Chronon 补丁的 3.12
构建才能工作。支持上游 CPython 3.13 及更新版本；不支持更早的版本。

Python 3.15 引入了规范的调试偏移格式。Chronon 仍会在声明支持之前明确验证并启用每个新的 Python 次版本。


## 运行时控制通道 { #runtime-control-channel }

`--control` 参数会打开一个旁路通道，让外部进程在不中断采集的情况下向正在运行的分析会话发送命令。它专为长时间运行或无限期的分析会话而设计，便于你按需获取快照、暂停和恢复采样，或从另一个进程优雅地停止分析。

支持两种传输类型：

- **FIFO** (`fifo:<path>`)：用于即发即弃命令的命名管道。你向管道写入命令；Chronon 读取并执行它。不会返回任何响应。FIFO 很简单，可配合基本的 shell
  工具使用 (`echo snapshot > /tmp/ctl`)。

- **Unix 套接字** (`unix:<path>`)：用于请求/响应交互的
  Unix 域套接字。发送方写入命令并读取一行回复：成功时为 `ok <command> [detail]`，失败时为 `err <command>
  <message>`。当你需要确认快照已写入，或构建对命令结果作出反应的工具时，这种方式非常有用。

该通道支持四个命令：`snapshot`（将当前数据刷新到磁盘并继续分析）、`stop`（优雅地停止）、`enable`
（恢复采集）和 `disable`（暂停采集；在重新启用之前样本会被丢弃）。

`snapshot` 命令对持续监控尤其有用。每个快照捕获迄今为止采集的所有数据，并将其写入一个带序号的文件（例如 `profile.001.svg`、`profile.002.svg`）。每次快照后分析会不间断地继续，因此你无需重启会话即可获得定期的检查点。

有关实际示例，请参见
[操作指南：使用控制通道](how-to.md#how-to-use-the-control-channel-for-runtime-commands)。有关完整的参数参考，请参见
[CLI 参考：控制通道选项](cli-reference.md#control-channel-options)。

Python API 通过
[`ProfileProcessJob.snapshot()`](../python-api/reference.md#chronon.types.ProfileProcessJob.snapshot)
提供相同的快照功能，它使用内部通道，而不是文件系统传输。


## 控制样本采集 { #controlling-sample-collection }

有两个选项控制 Chronon 采集多少数据，与输出格式无关。

### 采样速率 { #sampling-rate }

`--rate` 设置每个被捕获线程的采样频率。该值以每线程每秒样本数为单位，并接受简写后缀（`1k` 表示 1,000，`10k` 表示 10,000，依此类推），也支持
`12.3k` 这样的小数。默认值为 `100`（100 样本/秒/线程），对于大多数工作负载，它能以较低的开销提供良好的统计分辨率。设置为 `0`（或 `max`）表示最大速率：Chronon 会尽可能快地采集，两次采样之间不睡眠。

更多的样本数提供更细粒度的统计分辨率，当你需要区分相隔仅几毫秒的事件时，这一点很重要。较低的速率会降低性能分析器自身的 CPU
占用，当你在与目标相同的机器上进行分析，且不希望性能分析器与目标争抢 CPU 核心时，这一点很重要。

### 持续时间 { #duration }

`--duration` 设置分析的持续时长。它接受单位后缀——
`30`、`30s`、`1.5m`、`250ms`、`2h`——不带单位的数字按秒处理。默认值为 `0`，其含义如下：

- **启动命令时** (`run -- python3 pipeline.py`)：持续分析直到进程退出。
- **按 PID 附加时** (`run --pid`)：持续分析直到你按下 Ctrl+C。

对于大多数性能分析，即使以默认速率分析几秒钟，也能提供足够多的样本来识别瓶颈。
