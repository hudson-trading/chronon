# 用户指南 { #user-guide }

Chronon 是一款面向 Python 应用的高性能采样性能分析器 (sampling profiler)。它从外部附加到正在运行的进程，直接从进程内存中读取调用栈，无需注入代码、安装 agent，也无需重启任何程序。由于观测完全在外部进行，被分析的应用以全速运行，并且不会察觉自己正在被观测。

Chronon 使用 Rust 编写，支持 Linux 和 macOS 上的上游 CPython 3.13 至 3.15，包括自由线程构建版 (free-threaded build)。CPython 3.12 需要应用
Chronon 的 debug-offset 补丁。


## 快速开始 { #quick-start }

分析一个数据管道并生成 flamegraph：

```bash
chronon run -- python3 pipeline.py
```

附加到正在运行的进程，持续 30 秒：

```bash
chronon run --pid 12345 --duration 30
```

即时获取所有线程的栈转储：

```bash
chronon dump --pid 12345
```

在任意 Web 浏览器中打开生成的 `.svg` 文件，即可获得交互式可视化视图，点击即可放大查看特定调用路径。


## 本节内容 { #whats-in-this-section }

本节遵循 [Diataxis](https://diataxis.fr/) 框架。每个页面有不同的用途：

- **[教程](tutorial.md)**：一份动手实践、从头到尾的完整教程。你将安装 Chronon，分析一个真实程序，阅读 flamegraph，尝试 CPU 模式，附加到正在运行的进程，获取栈转储，并选择输出格式。如果你从未使用过 Chronon，请从这里开始。

- **[操作指南](how-to.md)**：面向任务的实践方案。每个方案针对一个具体目标：在 CPU 模式下分析、识别 GIL
  争用、捕获混合原生调用栈、分析子进程、使用控制通道执行运行时命令、分析 core dump、配置平台权限等。直接跳转到与你的场景匹配的方案即可。

- **[概念](concepts.md)**：帮助你理解其余内容的背景阅读材料。涵盖采样分析、分析模式与线程状态、
  flamegraph 结构、输出格式、原生栈展开 (unwinding)、阻塞式与非阻塞式采样、运行时控制通道、子进程编排，以及 core dump 分析。

- **[CLI 参考](cli-reference.md)**：全部三个子命令（`run`、`dump`、`replay`）的完整命令与选项参考。包含每个标志、其默认值以及用法示例。

实现细节请参阅
**[Chronon 工作原理](../internals/index.md)** 一节：先是高层架构概览，随后是各子系统的设计与实现细节。

如需在 Python 代码中以编程方式进行分析和结果解析，请参阅
**[Python API](../python-api/index.md)** 一节。
