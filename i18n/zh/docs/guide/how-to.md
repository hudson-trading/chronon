# 操作指南 { #how-to-guides }

本页提供常见性能分析任务的实用方法。每一节说明一个具体目标、所用命令以及执行结果。请直接跳到符合你情况的章节。与 [教程](tutorial.md) 不同（教程完整演示一个端到端流程），这些指南彼此独立，可以按任意顺序阅读。

完整的参数说明，请参阅 [CLI 参考](cli-reference.md)。关于这些方法背后的概念，请参阅
[概念](concepts.md)。

---

## 如何查看局部变量 { #how-to-inspect-local-variables }

你正在调试一个运行中的进程或 core dump，希望查看在捕获时刻局部变量和参数的值。

```bash
chronon dump --pid 12345 --locals
chronon dump --core /tmp/core.12345 --locals
```

使用 `--locals` 时，每个 Python 帧会内联显示其参数和局部变量，并按类型对值着色（字符串为绿色，数字为黄色，None/布尔值为品红色，容器为蓝色）。用户对象会展开为其属性（实例字典、split-key 字典，以及沿 MRO 遍历的 slotted 类），因此自定义类显示为
`attr=value` 键值对，而不是不透明的 `<ClassName at 0x...>`。双下划线属性 (dunder) 和内部 slot 默认隐藏，每个对象显示的属性数量有上限，超出部分用溢出标记表示，以免属性很多的实例淹没帧中的其他内容。

当你要调试解释器自身的状态（slot、dunder、内部引用）时，传入 `--locals=verbose` 以取消 dunder 过滤和可见属性数量上限：

```bash
chronon dump --pid 12345 --locals=verbose
```

遍历配额仍然生效，因此 verbose 输出依然有界。

值直接从远程内存中读取，不会在目标进程中执行任何代码，因此 `--locals` 可以安全地用于生产进程和 core
dump。过大或嵌套过深的对象会自动截断，并以
`...` 标记表示；循环引用显示为 `<recursion>`。

关于如何提取和渲染值的实现细节，请参阅
[内部原理：局部变量查看](../internals/locals.md)。

---

## 如何在 CPU 模式下进行性能分析 { #how-to-profile-in-cpu-mode }

你的程序混合了计算和 I/O，你希望专注于计算热点，而不让 I/O 噪声干扰分析结果。

默认模式 (`--mode wall`) 会记录每个样本，无论线程处于何种状态，这意味着 `time.sleep()`、网络等待和锁竞争都会出现在 profile 中。CPU 模式会过滤掉这些样本：

```bash
chronon run --mode cpu -- python3 pipeline.py
chronon run --mode cpu --pid 12345 --duration 30
```

CPU 模式会丢弃线程处于睡眠或 I/O 阻塞状态时采集的样本。生成的 flamegraph 只显示每次采样时正在 CPU 核心上执行的代码。

实用的做法是对同一程序分别用两种模式运行并进行比较。如果某个函数在挂钟时间 (wall-clock) profile 中很突出，但在
CPU profile 中不存在，说明它是 I/O 密集型：时间花在等待上，而不是计算上。如果某个函数在两者中都出现，它就是真正的计算热点，值得从算法层面进行优化。wall 与 CPU profile 之间的总样本数差异本身也能说明问题：大幅下降说明程序是严重的 I/O 密集型。

---

## 如何识别 GIL 竞争 { #how-to-identify-gil-contention }

你有一个多线程 Python 程序，其性能无法随线程数扩展。增加线程并没有提高吞吐量，甚至变得更差。你怀疑问题出在 GIL 上。

GIL 模式只在线程持有 Python 全局解释器锁时记录样本：

```bash
chronon run --mode gil --pid 12345 --duration 60
```

在 GIL profile 中占主导的函数会独占解释器，阻止其他 Python 线程运行。关键的诊断技巧是将同一工作负载的 CPU profile 与 GIL profile 进行比较。如果某个函数在 CPU 模式下很突出，但在
GIL 模式下几乎不存在，说明它在计算期间释放了 GIL（这是
NumPy、OpenSSL 及其他编写良好的 C 扩展的典型行为）。如果某个函数在 CPU 和 GIL 模式下都很突出，说明它在整个执行期间都持有解释器锁，并在此期间阻塞所有其他 Python 线程。

关于 `matrix_multiply`（NumPy，释放
GIL）与 `python_aggregation`（纯 Python，持有 GIL）的具体示例及并排 flamegraph，请参阅
[概念：分析模式与线程状态](concepts.md#profiling-modes-and-thread-state)。

要获得最丰富的 GIL 分析结果，可将 GIL 模式与 Gecko 输出格式结合使用，该格式会添加时间线标记，精确显示每个线程何时获取和释放锁：

```bash
chronon run --mode gil --duration 60 --format gecko -o gil.gecko.json --pid 12345
```

!!! warning "不要把 GIL 模式解读为总 CPU 开销"

    GIL 模式回答的是“谁持有解释器锁”，而不是“谁消耗
    CPU”。一个函数可能占用 80% 的 CPU 时间，但只在其中
    1% 的时间内持有 GIL。在决定将优化精力投入何处之前，务必将 CPU 和 GIL profile 放在一起比较。

---

## 如何找出慢速 import { #how-to-find-slow-imports }

你正在分析一个启动开销较大的脚本。Chronon 会直接显示慢速
import：默认情况下，每个 importlib 区域都会折叠为一个 `<import foo.bar>` 合成帧，标明正在加载的模块，底层的 bootstrap 调用栈会被隐藏。

```bash
chronon run -- python3 startup.py
```

生成的 flamegraph 中如果出现很宽的 `<import torch>`，就能立即告诉你启动时间花在了哪里；而以前同样的工作负载只会显示一堵难以区分的 `_find_and_load_unlocked` / `_gcd_import` /
`_call_with_frames_removed` 调用栈。

如果你需要恢复原始的 bootstrap 调用栈，例如调试
import 机制本身，请传入 `--show-importlib`：

```bash
chronon run --show-importlib -- python3 startup.py
```

如果你用 `--show-importlib` 捕获了二进制 profile，之后又决定去掉这些噪声，可以在 replay 时用 `chronon replay --hide-importlib` 将其过滤掉：

```bash
chronon replay profile.bin --hide-importlib -o profile.svg
```

在默认捕获方式下，bootstrap 帧已经被去除，因此在这种情况下 `replay --hide-importlib` 不起作用。

---

## 如何找出异常处理热点 { #how-to-find-exception-handling-hotspots }

（此模式需要 **Python 3.15**，以读取每个线程的异常状态。）

你怀疑异常处理的开销超出了应有的水平。也许你的代码使用异常进行控制流（例如迭代器中的 `StopIteration`，或字典查找中的 `KeyError`），你希望测量这部分开销。

异常模式只在线程存在活动异常时记录样本，包括异常传播期间（`raise` 之后、被捕获之前），或在 `except` 块内部、异常信息仍保存在线程状态中时：

```bash
chronon run --mode exception --pid 12345 --duration 30
```

从不抛出异常的函数会从 profile 中完全消失。剩下的是一幅聚焦的图景，显示程序在处理异常时把时间花在了哪里。这对于发现频繁触发的
try/except 模式中的隐藏开销，或了解哪些异常处理器开销最大，特别有用。

---

## 如何使用阻塞模式获得一致的调用栈 { #how-to-use-blocking-mode-for-consistent-stacks }

你在 profile 中看到很高的失败样本数，或者
`--show-stats` 报告了大量 `Incomplete walk` 错误。这是因为 Chronon 默认的非阻塞模式会在目标进程仍在运行时读取其内存，而在读取过程中改变调用栈的线程会产生撕裂（不一致）的帧链，性能分析器必须将其丢弃。这种情况可能在快速切换生成器时或在异步代码中出现。

阻塞模式在每次采样时短暂挂起线程，读取调用栈，然后恢复运行：

```bash
chronon run --blocking --rate 1k -- python3 pipeline.py
```

这保证了快照的一致性，代价是更高的开销。取舍很简单：非阻塞模式更快，对目标的影响几乎为零，但会丢弃部分样本。阻塞模式保留每个样本，但每次采样都会短暂暂停目标进程。

先使用非阻塞模式（默认）并检查 `--show-stats`。如果 `Incomplete walk` 错误低于几个百分点，其统计影响可以忽略，应继续使用非阻塞模式。只有当这些错误对你的工作负载影响显著时，才切换到阻塞模式。

!!! warning

    阻塞模式请使用适中的采样率（`--rate 1k` 或更低）。采样率过高时，目标进程停止的时间多于运行的时间，会导致明显变慢。从 `--rate 1k` 开始，只有在需要更高分辨率时才提高。

关于撕裂调用栈和挂起机制的完整技术细节，请参阅 [内部原理：阻塞与非阻塞](../internals/blocking-mode.md)。

---

## 如何捕获 Python + 原生混合调用栈 { #how-to-capture-hybrid-python-native-stacks }

flamegraph 显示某个 Python 函数占用了 profile 的大部分，但你怀疑真正的工作发生在它调用的 C 扩展内部。默认的纯 Python profile 只能看到 Python 包装层。

使用 `--native` 启用混合调用栈：

```bash
chronon run --native -- python3 pipeline.py
chronon run --native --pid 12345
```

使用 `--native` 时，每个样本会同时捕获 C 层调用栈（通过
DWARF 栈展开）和 Python 帧链，然后将它们合并为一条统一的调用轨迹。性能分析器会识别 Python 字节码求值循环在原生调用栈中的位置，并将这些帧替换为对应的 Python 帧，同时保留来自 C
扩展、系统库和 Python 运行时的原生帧。

### 示例 { #example }

假设有一个执行 NumPy 线性代数的程序：通过矩阵乘法计算协方差并进行 SVD 分解，两者都由 BLAS/LAPACK C 库支持：

```python
# native_demo.py
import numpy as np

def simulate_returns(n_assets=1500, n_days=2000):
    """Generate random daily returns."""
    rng = np.random.default_rng(42)
    return rng.standard_normal((n_days, n_assets)) * 0.02

def compute_risk(returns):
    """Covariance + SVD - hits BLAS dgemm and LAPACK dgesdd."""
    cov = returns.T @ returns / len(returns)
    U, s, Vt = np.linalg.svd(cov)
    return s

if __name__ == "__main__":
    returns = simulate_returns()
    for _ in range(5):
        compute_risk(returns)
```

不使用 `--native` 时，flamegraph 只显示 Python 函数。你可以看到 `compute_risk` 占主导，但 flamegraph 止步于 NumPy 的
Python 包装函数 `svd`；你无法看到 LAPACK 内部的 C 代码在做什么。

```bash
chronon run -- python3 native_demo.py
```

<div class="flamegraph-embed">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/native_python_only.svg"
          aria-label="纯 Python flamegraph">
    <img src="../../images/native_python_only.svg" alt="纯 Python flamegraph" />
  </object>
  <div class="caption">纯 Python - 悬停查看详情，点击缩放，Ctrl+F 搜索</div>
</div>

使用 `--native` 时，flamegraph 会细分到实际的 BLAS 和
LAPACK 例程：`dgemm_nn`（矩阵乘法）、`dgesdd_`（SVD
分解）、`dgebrd_`（SVD 内部的双对角化约简）以及
`dlange_`（矩阵范数计算）。这精确揭示了扩展内部哪些 C
函数开销较大，而这类洞察在没有原生调用栈时是看不到的。

```bash
chronon run --native -- python3 native_demo.py
```

<div class="flamegraph-embed flamegraph-embed--scrollable">
  <object class="flamegraph-svg" type="image/svg+xml" data="../../images/native_hybrid.svg"
          aria-label="显示 Python 帧和原生帧的混合 flamegraph">
    <img src="../../images/native_hybrid.svg" alt="显示 Python 帧和原生帧的混合 flamegraph" />
  </object>
  <div class="caption">混合模式 - 悬停查看详情，点击缩放，Ctrl+F 搜索</div>
</div>

原生栈展开会增加每个样本的开销（寄存器捕获、DWARF
解析、符号解析）。对于纯 Python 性能分析，默认的纯 Python 模式更快，输出也更清晰。只有当你确实需要查看编译扩展内部时才使用 `--native`，不要将其作为通用默认选项。

!!! note

    在最高采样率下，`--native` 可能导致性能分析器自身（而非目标进程）变慢约 75%。Chronon 会对此发出警告，并建议使用 `--rate 100k` 或更低的采样率。

---

## 如何分析非 Python 二进制程序 { #how-to-profile-a-non-python-binary }

你希望分析一个编译型可执行文件（C、C++、Rust、Go），它根本不是 Python 进程；或者你希望得到纯 C 层调用栈，不进行任何 Python 帧合并。

```bash
chronon run --native-only -- /usr/bin/myapp arg1 arg2
chronon run --native-only --pid 12345
```

`--native-only` 参数会完全跳过 Python 运行时检测，将目标作为普通原生二进制程序进行分析。它使用 DWARF 栈展开捕获 C 层调用栈，与 `--native` 处理混合调用栈中原生部分的方式完全相同，但完全不查找 Python 帧。这适用于任何可执行文件，而不仅限于 Python 进程。

---

## 如何配置调试符号 { #how-to-set-up-debug-symbols }

只有当目标二进制文件及其依赖库有可用的调试符号时，原生性能分析才能产生 `dgemm_nn` 和 `dgesdd_` 这样的函数名。没有符号时，原生帧会显示原始十六进制地址，这对分析没有帮助。

### Linux：本地调试文件与 debuginfod { #linux-local-debug-files-and-debuginfod }

Chronon 使用多个来源解析原生符号，按以下优先级顺序检查：

**1. GSYM 旁路文件 (sidecar)。** 在 `full` 模式下，如果有预构建的 GSYM 文件可用，Chronon 会对其进行内存映射。将 `app.gsym` 放在 `app` 旁边，或将其安装到调试根目录下的 `.build-id/ab/cdef....gsym` 或 `<root>/<absolute/path/to/app>.gsym`。
Chronon 会将 GSYM 的 Build ID 与已加载的 ELF 进行核对。使用
[`gsymtool`](https://github.com/pablogsal/gsym-rs) 创建旁路文件：

```bash
gsymtool convert ./app -o ./app.gsym
```

当文件缺失时，Chronon 会继续使用 DWARF。传入 `--with-gsym`（它隐含 `--native-symbols full`）或设置 `CHRONON_WITH_GSYM=true`，即可在后台构建缺失的文件。一个
nice 值为 19 的子进程每次转换一个文件，验证后将其发布到每用户缓存中。正在运行的符号解析器会在批次之间检查新文件。

`CHRONON_GSYM_CACHE_DIR` 用于在运行时选择缓存目录。自定义构建可以设置
`CHRONON_DEFAULT_GSYM_CACHE_DIR`。如果两者都未设置，Chronon 使用
`$XDG_CACHE_HOME/chronon/gsym`（或 `~/.cache/chronon/gsym`）。Chronon 在调试根目录中搜索已有旁路文件，这与托管缓存相互独立。即使禁用了生成功能，已有的缓存条目仍会被读取。

**2. 本地 `.build-id` 目录。** 如果安装了调试信息包，
Chronon 会通过匹配每个二进制文件中嵌入的 Build ID
自动找到它们。默认搜索路径为 `/usr/lib/debug`。你可以通过 `CHRONON_DEBUG_DIRS` 环境变量覆盖它（以冒号分隔的目录列表）：

```bash
export CHRONON_DEBUG_DIRS="/opt/debug:/usr/lib/debug"
```

**3. Debuginfod 服务器。** 如果设置了 `DEBUGINFOD_URLS` 环境变量，
Chronon 会查询远程服务器，为缺少本地调试文件的系统库获取调试信息：

```bash
# Ubuntu / Debian
export DEBUGINFOD_URLS="https://debuginfod.ubuntu.com"

# Fedora / RHEL
export DEBUGINFOD_URLS="https://debuginfod.fedoraproject.org/"

# Arch Linux
export DEBUGINFOD_URLS="https://debuginfod.archlinux.org"
```

**4. 内嵌符号。** Chronon 最后会回退到二进制文件自身保留的符号（通常是导出函数的 `.dynsym`）。

对于你自己的二进制文件，请在编译时加入调试信息（GCC/Clang 中的 `-g`），或在 strip 后的二进制文件旁保留 `.debug` 文件。

### macOS：dSYM 包 { #macos-dsym-bundles }

在 macOS 上，请确保 dSYM 包与二进制文件放在一起。
Xcode 会为调试构建自动生成这些文件。

---

## 如何分析子进程 { #how-to-profile-subprocesses }

你的应用通过 `multiprocessing`、
`subprocess`、`concurrent.futures.ProcessPoolExecutor` 或其他机制创建子进程。默认情况下，Chronon 只分析根进程。
`--subprocesses` 参数可以自动发现并分析整个进程树。

```bash
chronon run --subprocesses -- python3 parallel_etl.py
chronon run --subprocesses --pid 12345
```

启用后，Chronon 会监控目标进程下的整个进程树。当其中任何位置出现 Python 进程时，会自动启动一个独立的 Chronon 实例对其进行分析。中间的进程不必是
Python：通过 shell 脚本或其他启动器启动的 worker
同样可以被发现。每个性能分析器会一直运行到其对应的进程退出，即使启动该进程的父进程已经退出。

在 `--perf` 模式下，`--subprocesses` 使用 perf 继承机制，而不是启动子 Chronon 性能分析器。子进程的样本会写入与根进程相同的输出中。

### 示例 { #example_1 }

一个创建四个 worker 进程的程序，每个进程都执行矩阵运算：

```python
# subprocess_demo.py
from multiprocessing import Process
import numpy as np

def process_chunk(chunk_id):
    """Each worker does matrix math on its chunk."""
    rng = np.random.default_rng(chunk_id)
    data = rng.standard_normal((500_000, 10))
    data = (data - data.mean(axis=0)) / data.std(axis=0)
    cov = data.T @ data / len(data)
    np.linalg.eigh(cov)

if __name__ == "__main__":
    procs = [Process(target=process_chunk, args=(i,)) for i in range(4)]
    for p in procs:
        p.start()
    for p in procs:
        p.join()
```

```bash
chronon run --subprocesses -o profile.svg -- python3 subprocess_demo.py
```

```
● Running: python3 subprocess_demo.py
● Attaching to process 97585...
● Profiling (Ctrl-C to stop)...
● Subprocess tracking enabled (python attach; --mode wall; Python children only; grace 1.5s)
● Tracking subprocess 97586 -> profile.97586.svg
● Tracking subprocess 97587 -> profile.97587.svg
● Tracking subprocess 97588 -> profile.97588.svg
● Tracking subprocess 97589 -> profile.97589.svg

● Collected 182,807 samples in 0.4s
● Writing to profile.svg...
● profile.svg written successfully!
● Shutting down 4 subprocess profiler(s)...
● Subprocess shutdown complete
● Subprocess summary: 4 discovered, 4 attached, 0 exited before attach
```

Chronon 会在每个子进程启动时发现它，并为其启动一个性能分析器。每个子进程都有自己的输出文件，文件名中包含其 PID。主进程的 flamegraph 显示时间花在 multiprocessing
管理代码中，而每个 worker 的 flamegraph 显示时间花在
`process_chunk` 中。

使用 `chronon run --perf --subprocesses` 时，子进程样本会包含在父进程输出中，而不是生成单独的子进程文件。perf 模式使用内核继承机制，因此 `--poll-interval` 不适用。

### 输出文件命名 { #output-file-naming }

文件名由父进程的输出路径派生，并在扩展名之前插入子进程的 PID：

| 父进程输出 | 子进程 PID | 子进程输出 |
|---------------|-----------|--------------|
| `profile.svg` | 45678 | `profile.45678.svg` |
| `out.gecko.json` | 45678 | `out.45678.gecko.json` |
| （默认） | 45678 | `profile.45678.svg` |

### 轮询间隔 { #poll-interval }

`--poll-interval` 参数控制 Chronon 检查新子进程的频率。它接受单位后缀（`100ms`、`1s`）；不带单位的数字按毫秒处理：

```bash
chronon run --subprocesses --poll-interval 100ms -- python3 parallel_etl.py
```

默认值为 `500ms`。较小的值能更快发现子进程，但会消耗更多资源。较大的值可以降低开销，但可能错过存活时间很短的进程。

使用 `--native-only` 时，子进程跟踪会分析树中的每个进程，无论其是否为 Python。在默认模式下，只分析 Python 进程。

### 父进程已退出的进程 { #processes-whose-parent-has-exited }

启动器可能启动一个 worker 后立即退出 (`sh -c 'python3 worker.py &'`)，使该 worker 在进程树中没有父进程。Chronon 通过它从进程树继承的进程组来识别它。这带来两个限制：

- 如果 worker 还脱离了该进程组（`setsid`、
  `start_new_session=True`），则会被遗漏。
- 如果所有命令共享同一个进程组（脚本、CI 作业、容器入口程序），则可能会误捕获该组中无关的进程。

---

## 如何为 profile 添加标签并区分不同捕获 { #how-to-label-profiles-and-tell-captures-apart }

使用标签可以区分同一程序的多次捕获，包括合并到同一个 profile 中的各个 worker 的捕获。

每个 profile 已经自动记录捕获时的主机、用户、pid、命令行和时间戳。你可以用 `--label` 在此基础上添加自定义标签：

```bash
chronon run --label rank=0 --label job=nightly \
    -f binary -o rank0.chronon -- python train.py
```

要从目标进程的环境变量中获取标签，请使用 `--label-from-env`。这对于调度器提供的值（例如 `SLURM_PROCID`）很有用。只写变量名时，标签名与变量名相同；`label=VAR` 可以重命名标签。目标进程中未设置的变量会被跳过：

```bash
chronon run --label-from-env rank=SLURM_PROCID --label-from-env EXPERIMENT \
    -f binary -o worker.chronon -- python train.py
```

重复同一个键时保留最后一个值（`--label rank=0 --label rank=1` 记录为
`rank=1`），因此所有输出格式对标签的含义保持一致。

标签按进程存储，因此合并时会保留每个 rank 的标签：

```bash
chronon replay --merge rank0.chronon rank1.chronon -f binary -o merged.chronon
```

使用 `chronon replay` 查看 profile 记录的内容，它会在头部打印元数据：

```bash
chronon replay rank0.chronon -f binary -o /dev/null
```

```
● Profile metadata
  ...
  Profiler: chronon 0.11.0
  Process: 40264
    Host: worker-07
    User: alice
    Command line: python train.py
    Label rank: 0
    Label job: nightly
```

元数据在 replay 和 merge 过程中完整保留，Python API
通过 `Profile.host`、`.user`、`.command_line`、`.labels` 和
`.processes` 提供这些信息。请参阅
[CLI 参考：捕获元数据](cli-reference.md#capture-metadata)。

---

## 如何分析 core dump { #how-to-analyze-a-core-dump }

一个 Python 进程崩溃了，操作系统写出了 core dump。你希望提取 Python 调用栈，以了解进程在崩溃时刻正在做什么。这就是事后调试 (post-mortem debugging)：进程已经不在了，但它的内存映像保留了下来。

此功能 **仅支持 Linux**。

=== "快速 core 分诊"

    ```bash
    chronon dump --core /path/to/core
    ```

=== "Python + 原生混合崩溃分析"

    ```bash
    chronon dump --core /path/to/core --native --lib-method auto
    ```

Chronon 读取 core 文件，在保存的内存映像中定位 Python 运行时结构，并像处理运行中的进程一样遍历帧链。输出会显示每个线程的完整调用栈，包括函数名、文件名和行号。core dump 和运行中的进程使用同一套代码路径。

加上 `--native` 会生成 Python + C 混合调用栈，显示从
`main()` 经过 C 扩展进入 Python 的完整调用链。这对于
C 扩展中的崩溃特别有用，因为仅凭 Python
回溯可能无法显示真正的崩溃位置。

### 在系统上启用 core dump { #enabling-core-dumps-on-your-system }

大多数系统默认禁用 core dump 或限制其大小。要启用它们：

```bash
# Remove the core file size limit
ulimit -c unlimited

# Configure where core dumps are written
echo "/tmp/core.%p" | sudo tee /proc/sys/kernel/core_pattern
```

这会将 core dump 写入 `/tmp/core.<PID>`。

### 从运行中的进程捕获 core { #capturing-a-core-from-a-running-process }

你不必等到崩溃发生。`gcore` 可以在不终止进程的情况下捕获运行中进程的内存：

```bash
gcore -o /tmp/core 12345
```

这会创建 `/tmp/core.12345`，同时进程 12345 继续运行。这对于捕获行为异常但仍然存活的进程的状态很有用。

### 用于符号解析的库发现 { #library-discovery-for-symbol-resolution }

要解析 core dump 中的符号，Chronon 必须找到进程崩溃时已加载的共享库。`--lib-method` 参数控制使用哪种发现方法：

```bash
chronon dump --core /path/to/core --lib-method auto        # default: try both
chronon dump --core /path/to/core --lib-method rendezvous
chronon dump --core /path/to/core --lib-method nt-file
```

**Rendezvous** 使用动态链接器的 `r_debug` 结构查找已加载的库，在大多数情况下都能工作。**NT_FILE** 读取 core 文件中的
`NT_FILE` note，其中列出了内存映射的文件；它是
rendezvous 失败时的后备方法。**Auto** 会尝试两者。

!!! tip "方法回退策略"

    首先使用 `auto`。如果原生符号解析不完整，依次用显式的 `rendezvous` 和 `nt-file` 重试，并保留解析出最多帧的那次结果。

### 实际注意事项 { #practical-considerations }

保留原始二进制文件。当分析机器上有崩溃时使用的确切二进制文件和共享库时，core dump 分析效果最好。如果 core 是在另一台机器上生成的，请将 Python 二进制文件和相关的 `.so` 文件一起复制过来。

调试符号对原生帧很重要。没有符号时，原生帧显示原始地址。Python 帧始终通过解释器自身的元数据解析，因此即使没有调试符号也能正常工作。

core dump 可能很大。内存中有大量数据的 Python 进程可能产生数 GB 的 core 文件。请使用 `gcore` 进行有针对性的捕获，而不是启用全系统范围的 core dump。

你可以将 core dump 分析与实时性能分析结合使用。如果某个进程间歇性崩溃，可以用 Chronon 的实时分析 (`run`) 来了解其正常行为，再用 `dump --core` 来了解崩溃原因。同一个工具、同一种输出格式、同一套思维模型。

---

## 如何输出到 Firefox Profiler { #how-to-output-to-firefox-profiler }

你需要比静态 flamegraph 更丰富的分析：一条显示行为在分析过程中如何变化的时间线、按线程的视图、GIL/CPU 状态标记，或交互式调用树。

```bash
chronon run --format gecko -o profile.gecko.json -- python3 pipeline.py
```

```
● Collected 522,810 samples in 2.0s
● Writing to profile.gecko.json...
Gecko profile written to profile.gecko.json
Open in Firefox Profiler: https://profiler.firefox.com/
```

要查看输出，请在浏览器中打开
[profiler.firefox.com](https://profiler.firefox.com/) 并加载该 JSON 文件。Firefox Profiler 完全在客户端运行；你的数据不会离开你的机器。

Firefox Profiler 提供带彩色标记的时间线，显示
GIL 状态转换、CPU 活动和垃圾回收。你可以选择一个时间范围，只分析该部分。它还提供调用树视图、flamegraph 视图，以及显示 GIL 持有/释放、CPU 运行/空闲和 GC 活动区间标记的标记图表。

!!! tip

    使用 `--gecko-skip-idle` 可以从输出中排除空闲线程。对于有很多空闲线程的进程（Web 服务器、线程池），这会生成更小的文件和更清晰的可视化结果。

!!! note

    使用 Gecko 格式时，无论 `--mode` 如何设置，Chronon 都会自动捕获完整的线程状态元数据（GIL、CPU、GC），因为完整的信息对 Firefox Profiler 更有帮助。

---

## 如何输出到 Speedscope { #how-to-output-to-speedscope }

你需要 Sandwich 视图（某个特定函数的调用者和被调用者），或者你更喜欢 Speedscope 的界面及其 Time Order 视图，用于理解被 flamegraph 折叠掉的执行模式。

```bash
chronon run --format speedscope -o profile.speedscope.json -- python3 pipeline.py
```

在 [Speedscope](https://www.speedscope.app/) 中打开结果，或在本地安装 Speedscope。与 Firefox Profiler 一样，它在客户端运行。

Speedscope 提供三种视图。**Time Order** 按时间顺序显示函数调用，便于发现模式和阶段。**Left
Heavy** 像 flamegraph 一样将相同的调用栈归组，适合查找热点。**Sandwich** 允许你选择一个函数，同时查看其调用者和被调用者，便于了解一个函数在不同调用点上的使用方式。

---

## 如何捕获二进制 profile 以供后续分析 { #how-to-capture-binary-profiles-for-later-analysis }

你在生产环境中进行性能分析，希望尽量降低开销；或者你希望只采集一次 profile，然后从中生成多种输出格式，而无需重新分析。

```bash
chronon run --format binary -o profile.bin -- python3 pipeline.py
```

二进制文件无法直接查看。它们的目的是高效捕获：由于分析期间不构建可视化数据结构，采样循环运行得更快。二进制格式对时间戳和字符串/帧表使用增量 (delta) 压缩，并默认启用 zstd 压缩。

因此，二进制格式非常适合以下场景：希望尽量降低性能分析器开销的生产环境、需要归档 profile 以供后续分析，以及希望从同一次捕获中同时生成 flamegraph
和 Gecko profile 的工作流。要禁用压缩，请传入
`--binary-compression false`。

之后要将捕获的二进制 profile 转换为其他任何格式，请使用
`chronon replay`：

```bash
# Render the same capture into multiple visualizations
chronon replay profile.bin -o profile.svg
chronon replay profile.bin --format gecko       -o profile.gecko.json
chronon replay profile.bin --format speedscope  -o profile.speedscope.json
chronon replay profile.bin --format stackcollapse -o profile.folded
```

replay 进度写入 **stderr**，因此你可以将 stdout 通过管道输出到文件或其他工具，而不会破坏输出内容。传入
`--full-filenames` 可以在渲染输出中保留完整路径而不是基本文件名，当多个包中的模块使用相同文件名时，这很有帮助。

---

## 如何配置平台权限 { #how-to-set-up-platform-permissions }

Chronon 通过读取目标进程的内存来捕获调用栈。这在大多数操作系统上都需要提升的权限。附加权限是最常见的配置问题；如果 Chronon 无法附加，几乎可以肯定是操作系统阻止了它。

### Linux { #linux }

Chronon 使用 `process_vm_readv` 和 `ptrace` 读取目标进程的内存。默认的 Yama ptrace scope 为 1，只允许父进程进行跟踪，这意味着 Chronon 默认无法附加到任意进程。

perf 模式 (`chronon run --perf`) 使用 Linux perf events，而不是
ptrace 采样。它通常需要 `kernel.perf_event_paranoid=-1`、root
或 CAP_PERFMON，也可能受到 perf 环形缓冲区内存锁定预算 (`kernel.perf_event_mlock_kb`) 或过大的
`--native-stack-size` 的限制。如果只是内核调用栈被拒绝，请传入
`--kernel false` 以采集用户态调用栈。

最快的解决方法是在本次启动期间放宽 ptrace scope：

```bash
echo 0 | sudo tee /proc/sys/kernel/yama/ptrace_scope
```

这允许任何进程跟踪同一用户拥有的任何其他进程。在共享系统上，如果这样过于宽松，可以改为给
Chronon 二进制文件授予 `CAP_SYS_PTRACE`：

```bash
sudo setcap cap_sys_ptrace=ep $(which chronon)
```

你也可以以 root 身份运行 Chronon，这会绕过所有 ptrace 限制。

### macOS { #macos }

Chronon 使用 `task_for_pid()` 访问目标进程。这需要以 root 身份运行、为二进制文件添加
`com.apple.security.cs.debugger` entitlement，或调整系统完整性保护（System Integrity Protection，不推荐）。

最简单的方法是使用 `sudo` 运行：

```bash
sudo chronon run --pid 12345
```

在 macOS 上，请使用 Ctrl-C 或 SIGTERM 停止原生性能分析。如果 Chronon 在目标线程被挂起时收到 SIGKILL，Chronon 退出时 Mach 不会释放该线程的挂起计数，该线程可能一直处于停止状态。

---

## 如何使用控制通道执行运行时命令 { #how-to-use-the-control-channel-for-runtime-commands }

你预计会有一个长时间运行的分析会话，并希望在不停止采集的情况下与之交互：拍摄某一时刻的快照、暂停/恢复采样，或从另一个终端优雅地停止。

`--control` 参数会准备一个通道，在分析持续不间断进行的同时接收来自外部进程的命令。

### 使用 FIFO 发送即弃式命令 { #fire-and-forget-with-fifos }

命名管道 (FIFO) 是最简单的选项。写入一条命令；Chronon
读取并执行它。不会返回任何响应。

```bash
chronon run --control fifo:/tmp/chronon-ctl -- python3 app.py
```

在另一个终端中：

```bash
# Take a snapshot (writes current data to a sequenced file)
echo snapshot > /tmp/chronon-ctl

# Pause collection (profiling continues, samples discarded)
echo disable > /tmp/chronon-ctl

# Resume collection
echo enable > /tmp/chronon-ctl

# Stop profiling gracefully
echo stop > /tmp/chronon-ctl
```

FIFO 非常适合不需要确认命令是否成功的脚本化工作流。

### 使用 Unix socket 进行请求/响应 { #requestresponse-with-unix-sockets }

Unix 域套接字提供结构化的回复，让发送方知道命令是否成功，并可以读取结果：

```bash
chronon run --control unix:/tmp/chronon.sock -- python3 app.py
```

在另一个终端中：

```bash
printf 'snapshot\n' | socat - UNIX-CONNECT:/tmp/chronon.sock
# => ok snapshot /tmp/profile.001.svg

printf 'snapshot\n' | socat - UNIX-CONNECT:/tmp/chronon.sock
# => ok snapshot /tmp/profile.002.svg

printf 'stop\n' | socat - UNIX-CONNECT:/tmp/chronon.sock
# => ok stop
```

响应采用简单格式：成功时为 `ok <command> [detail]`，失败时为 `err <command> <message>`。

### 支持的命令 { #supported-commands }

| 命令 | 说明 |
|---------|-------------|
| `snapshot` | 以带序号的文件名将当前数据写入磁盘，并继续分析 |
| `stop` | 优雅地停止分析 |
| `enable` | 恢复样本采集（在之前执行 `disable` 之后） |
| `disable` | 暂停样本采集；在 `enable` 之前样本会被丢弃 |

启用 `--subprocesses` 时，请将命令发送到根控制通道。快照、暂停和恢复会作用于所有已附加的 worker 性能分析器。在暂停期间附加的 worker 会以暂停状态启动。使用 `--merge` 时，快照会将各 worker 的数据合并到一个输出文件中；否则每个 worker 各自写入快照。回复会报告有多少 worker 确认了该命令，并指出未完成的广播。`stop` 会关闭整个分析会话。

### 快照文件命名 { #snapshot-file-naming }

快照文件根据输出路径按顺序命名：

| 输出路径 | 快照 1 | 快照 2 |
|-------------|------------|------------|
| `profile.svg` | `profile.001.svg` | `profile.002.svg` |
| `out.gecko.json` | `out.001.gecko.json` | `out.002.gecko.json` |

每个快照包含截至该时刻采集的所有数据。快照之后分析继续进行，因此后续快照包含的数据会逐渐增多。

!!! tip

    将 `--control` 与 `--duration 0`（默认值）结合使用，可以进行无限期分析，并通过控制通道显式停止。这适用于希望按需拍摄快照、而不是按固定计划拍摄的生产监控场景。

---

## 如何排查分析失败 { #how-to-troubleshoot-profiling-failures }

出了问题：零样本、权限错误、空
flamegraph，或意外偏高的失败率。首先启用详细日志，它会打印分析过程中每一步的详细诊断信息：

```bash
RUST_LOG=debug chronon run --pid 12345
```

**“Permission denied”** 表示操作系统阻止了访问。对于普通采样，这通常是 ptrace 限制；对于 `--perf`，通常是 Linux perf 权限问题，例如 `kernel.perf_event_paranoid`、
CAP_PERFMON 或 perf 内存锁定预算。一次性的解决方法请参阅上文的
[如何配置平台权限](#how-to-set-up-platform-permissions)。

**“Chronon couldn't start `<program>`”** 表示目标命令无法执行。请修正命令路径、可执行权限位或环境；这不是 Linux perf 或 ptrace 权限问题。

**“Could not find Python runtime”** 表示目标不是上游 CPython
3.13+，或是未打补丁的 CPython 3.12 进程，或者运行时尚未初始化。如果你通过 `run --` 分析脚本，Chronon 会自动等待初始化完成。如果你通过 PID 附加，目标可能运行的是
Chronon 不支持的旧版 Python。

**无样本 / 无输出** 表示 Chronon 没有产生可 replay 的输出样本。它会删除该路径下的旧输出，而不是留下过时的
profile。请尝试更长的持续时间、更低的采样率，或在目标处于活跃状态时进行分析。在 `--perf` 模式下，这可能表示目标在整个运行期间处于空闲、睡眠或阻塞状态，因为 perf 只对 CPU 时间采样。也可能表示 perf 事件已记录，但调用栈被过滤或截断；请使用 `--show-stats` 重试，检查附加目标的 Python perf 支持，或降低 `--native-stack-size`。

**失败样本数偏高** 对于深度递归、快速切换生成器/协程或大量使用 asyncio 的程序来说是正常的。性能分析器在目标运行时读取调用栈，并丢弃不一致的读取结果。使用
`--show-stats` 查看详细的错误分类。如果 `Incomplete walk`
错误对你的工作负载影响显著，请切换到阻塞模式（参阅
[如何使用阻塞模式](#how-to-use-blocking-mode-for-consistent-stacks)），它以略高的开销为代价消除撕裂的调用栈。
