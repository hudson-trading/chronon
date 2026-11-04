# 教程 { #tutorial }

一份动手实践、从头到尾的完整教程。你将安装 Chronon，对一个真实程序进行性能分析 (profiling)，阅读 flamegraph，尝试 CPU 模式，附加到正在运行的进程，获取栈转储 (stack dump)，并选择输出格式。如果你从未使用过 Chronon，请从这里开始。

!!! info "前提条件"

    一个终端，以及上游 CPython 3.13+，或经过 Chronon 补丁的 CPython 3.12
    构建版本。在 Linux 上，请确保你拥有 ptrace 权限；参见
    [如何设置平台权限](how-to.md#how-to-set-up-platform-permissions)。


## 安装 { #installation }

从 [GitHub Releases](https://github.com/hudson-trading/chronon/releases) 下载预构建的归档文件，或按照项目 README 中的说明，从 [GitHub 仓库](https://github.com/hudson-trading/chronon)
构建 Chronon。发布归档提供 x86-64
和 Arm64 Linux 以及 Apple Silicon macOS 版本。请确保生成的 `chronon`
二进制文件位于你的 `PATH` 中。

验证安装：

```bash
chronon --help
```

如果这条命令打印出了帮助文本，那你已经比一半的调试工作做得更好了。


## 你的第一个性能分析 { #your-first-profile }

创建一个信号处理流水线，用于生成、平滑和分析数据：

```python
# first_profile.py
import numpy as np

def generate_signal(n=10_000_000):
    """Create a noisy composite signal."""
    rng = np.random.default_rng(42)
    t = np.linspace(0, 100, n)
    return np.sin(2 * np.pi * t) + rng.standard_normal(n) * 0.5

def smooth(signal, window=500):
    """Moving-average filter via convolution."""
    kernel = np.ones(window) / window
    return np.convolve(signal, kernel, mode="same")

def compute_spectrum(signal):
    """FFT power spectrum."""
    fft = np.fft.rfft(signal)
    return np.abs(fft) ** 2

def run_analysis():
    signal = generate_signal()
    cleaned = smooth(signal)
    spectrum = compute_spectrum(cleaned)
    return spectrum

if __name__ == "__main__":
    for _ in range(3):
        run_analysis()
```

对其进行性能分析：

=== "启动一个命令（最常见）"

    ```bash
    chronon run -- python3 first_profile.py
    ```

=== "附加到已有进程"

    ```bash
    chronon run --pid 12345 --duration 30
    ```

无需修改代码，无需装饰器，也无需任何献祭仪式。

Chronon 会启动脚本、附加到该进程，并开始采样 (sampling)：

```
● Running: python3 first_profile.py
● Attaching to process 97543...
● Profiling (Ctrl-C to stop)...

● Collected 7,010 samples in 1.5s
● Writing to profile.97543.svg...
● profile.97543.svg written successfully!
```

输出告诉你：

- 共捕获了 **7,010 个样本**：即调用栈的快照。
- 结果是一个 SVG flamegraph。

传入 `--show-stats` 可在运行结束时输出更详细的信息，其中还会报告采样尝试总数、失败样本数和失败百分比，以及按错误类型的细分统计。

!!! tip "快速健全性检查"

    一次正常的首次运行应显示：附加/启动消息、非零的样本数，以及已写入的输出文件。如果样本数接近零，请延长运行时间，或在程序活跃工作期间进行分析。


## 阅读 flamegraph { #reading-the-flamegraph }

在浏览器中打开 SVG。你会看到表示调用栈的嵌套矩形，其宽度与样本数成正比：

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/getting_started.svg"
          aria-label="入门 flamegraph">
    <img src="../../images/getting_started.svg" alt="入门 flamegraph" />
  </object>
  <div class="caption">入门示例 - 悬停查看详情，点击缩放，Ctrl+F 搜索</div>
</div>

在这个例子中，`generate_signal`、`smooth` 和 `compute_spectrum`
各自占据了相当比例的样本。矩形的宽度表示该函数消耗了多少时间（直接消耗，或通过其调用的函数间接消耗）。

你可以：

- **悬停**在矩形上，查看函数名、文件、行号和样本数。
- **点击**以放大该子树。
- 按名称**搜索**函数。

关于 flamegraph 结构的更深入解释，请参见
[概念：flamegraph](concepts.md#flamegraphs)。


## 尝试 CPU 模式 { #trying-cpu-mode }

默认情况下，Chronon 使用**挂钟模式 (wall-clock mode)**，无论线程处于何种状态都会记录每个样本。如果只想关注 CPU 热点，请使用 CPU 模式：

```bash
chronon run --mode cpu -- python3 first_profile.py
```

挂钟模式显示经过时间花在了哪里（包括 I/O 等待和休眠）。
CPU 模式显示 CPU 周期实际消耗在哪里，所有空闲时间都会被过滤掉。

如果某个函数在挂钟和 CPU 两种分析结果中都很突出，它就是真正的计算热点。如果它在挂钟模式中突出、却在 CPU 模式中缺失，那么它是
I/O 密集型的。完整说明请参见 [概念：分析模式与线程状态](concepts.md#profiling-modes-and-thread-state)。


## 附加到正在运行的进程 { #attaching-to-a-running-process }

如果你已经有一个正在运行的 Python 进程（长时间运行的 ETL 作业、
Jupyter 内核、训练循环），你可以通过 PID 附加到它，而无需重启：

```bash
chronon run --pid 12345 --duration 30
```

这会采集 30 秒的样本，然后写出 flamegraph。目标进程不会察觉自己正在被分析，并继续全速运行。

你可以随时按 Ctrl+C 提前停止；Chronon 会使用已采集到的样本完成输出。

你的进程会安然无恙，而你的谜团可能就没那么幸运了。


## 栈转储 { #stack-dumps }

如需快速查看进程**此刻**正在做什么，请使用 `dump`：

!!! info "何时使用 `run`，何时使用 `dump`"

    当你需要一段时间内的统计热点和输出文件时，使用 `run`。当你需要立即获取当前线程状态的回溯 (backtrace) 时，使用 `dump`。

```bash
chronon dump --pid 12345
```

这会打印每个线程的完整调用栈，并附带状态标记和源代码上下文：

```
● Stack dump for PID 97626

  Interpreter #0

    ◎ Thread 97626 IDLE
      ├   0 smooth → first_profile.py:50
      ╰   1 <module> → first_profile.py:65
```

状态标记说明了每个线程正在做什么：

| 标记 | 含义 |
|-------|---------|
| **GIL** | 线程持有全局解释器锁 |
| **CPU** | 线程正在某个 CPU 核心上执行 |
| **WAIT** | 线程正在等待获取 GIL |
| **ERR** | 线程有一个活动的异常 |
| **IDLE** | 以上都不是（休眠、等待 I/O 等） |

`dump` 是诊断卡住或缓慢进程的最快方式。没有输出文件，无需等待，只有即时的回溯。

!!! tip "使用 `--locals` 在转储中查看局部变量"

    默认情况下，Chronon 只显示函数名和源代码行。传入 `--locals` 可在每个栈帧中包含局部变量名及其值。


## 选择输出格式 { #choosing-an-output-format }

默认情况下，Chronon 输出 SVG flamegraph。你可以通过 `--format`
选择其他格式：

```bash
# Firefox Profiler (timeline, call tree, markers)
chronon run --pid 12345 --format gecko -o profile.gecko.json

# Speedscope (time-ordered and left-heavy views)
chronon run --pid 12345 --format speedscope -o profile.speedscope.json

# Compact binary (fastest capture, replay later)
chronon run --pid 12345 --format binary -o profile.bin

# Write a local flamegraph and stream the same samples to Pyroscope
chronon run --pid 12345 --format flamegraph --format pyroscope -o profile.svg
```

关于每种格式的分步说明，请参见 [操作指南](how-to.md#how-to-output-to-firefox-profiler)；关于何时选择哪种格式，请参见
[概念：输出格式](concepts.md#output-formats)。


## 后续步骤 { #next-steps }

- **[操作指南](how-to.md)**：面向具体目标的任务型实践方法，包括用于长时间运行会话的运行时控制通道。
- **[概念](concepts.md)**：关于分析模式、
  flamegraph、原生栈、控制通道等内容的背景阅读。
- **[CLI 参考](cli-reference.md)**：完整的命令和选项参考。
- **[Python API](../python-api/index.md)**：在 Python 代码中以编程方式进行性能分析和分析结果处理。
