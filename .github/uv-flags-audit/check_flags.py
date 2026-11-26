import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import sysconfig
from tempfile import TemporaryDirectory

uv = os.environ["AUDIT_UV"]
version = os.environ["AUDIT_PYTHON"]
cli = shutil.which("chronon")
assert cli is not None
privilege = ["sudo", "-n", "-E"] if sys.platform == "darwin" else []
assert subprocess.check_output([cli, "--version"], text=True).strip() == "chronon 0.17.1"
managed = Path(os.environ["UV_PYTHON_INSTALL_DIR"]).resolve()
assert Path(sys._base_executable).resolve().is_relative_to(managed)
assert bool(sysconfig.get_config_var("Py_GIL_DISABLED")) == version.endswith("t")
print("CPython", sys.version.split()[0], version, "perf trampoline:", sysconfig.get_config_var("PY_HAVE_PERF_TRAMPOLINE"))

with TemporaryDirectory(prefix="uv-chronon-flags-") as name:
    root = Path(name)
    source = root / "workload.c"
    library = root / ("workload.dylib" if sys.platform == "darwin" else "workload.so")
    source.write_text("""
#include <stdint.h>
#include <time.h>

static uint64_t now_ns(void) {
    struct timespec time;
    clock_gettime(CLOCK_MONOTONIC, &time);
    return (uint64_t)time.tv_sec * 1000000000 + (uint64_t)time.tv_nsec;
}

__attribute__((noinline, visibility("default")))
void audit_uv_native_leaf(void) {
    const uint64_t end = now_ns() + 35000000;
    volatile uint64_t value = 5;
    while (now_ns() < end) {
        for (unsigned j = 0; j < 4000; j++) {
            value = value * 7 + j;
        }
    }
}
""")
    subprocess.run([
        "cc", "-g", "-O1", "-fno-omit-frame-pointer",
        *(["-dynamiclib"] if sys.platform == "darwin" else ["-shared", "-fPIC"]),
        str(source), "-o", str(library),
    ], check=True)
    workload = root / "workload.py"
    workload.write_text("""
import ctypes
import sys
import time

library = ctypes.CDLL(sys.argv[1])

def audit_uv_python_cpu():
    stop = time.monotonic() + .035
    while time.monotonic() < stop:
        sum(range(1300))

def audit_uv_python_leaf():
    print("WORKLOAD READY", flush=True)
    end = time.monotonic() + 2
    while time.monotonic() < end:
        library.audit_uv_native_leaf()
        audit_uv_python_cpu()

audit_uv_python_leaf()
""")
    direct = [sys.executable, str(workload), str(library)]
    nested = [
        uv, "run", "--no-config", "--no-project", "--managed-python",
        "--python", version, "python", str(workload), str(library),
    ]
    cases = [("direct-native", ["--native"], direct, True)]
    if sys.platform == "linux":
        cases.append(("direct-perf", ["--perf", "--kernel", "false"], direct, True))
    if version == "3.14":
        cases.append(("cold-nested-native", ["--native"], nested, False))
        if sys.platform == "linux":
            cases.extend([
                ("cold-nested-perf", ["--perf", "--kernel", "false"], nested, False),
                ("cold-nested-perf-tree", ["--perf", "--kernel", "false", "--subprocesses"], nested, False),
            ])
    failed = []
    for label, flags, target, require in cases:
        output = root / f"{label}.folded"
        env = os.environ.copy()
        if label.startswith("cold-"):
            env["UV_CACHE_DIR"] = str(root / f"{label}-cache")
        result = subprocess.run(
            [*privilege, cli, "run", *flags, "-f", "stackcollapse", "-r", "200",
             "-o", str(output), "--show-stats", "--", *target],
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=40, env=env,
        )
        rows = output.read_text().splitlines() if output.exists() else []
        py_count = sum("audit_uv_python_" in row for row in rows)
        native_count = sum("audit_uv_native_leaf" in row for row in rows)
        hybrid_count = sum("audit_uv_python_" in row and "audit_uv_native_leaf" in row for row in rows)
        summary = {
            "case": label,
            "exit": result.returncode,
            "python_stacks": py_count,
            "native_stacks": native_count,
            "mixed_stacks": hybrid_count,
            "folded_rows": len(rows),
        }
        print(json.dumps(summary), flush=True)
        print(result.stdout)
        relevant = [row for row in rows if "audit_uv_" in row]
        if relevant:
            print("Workload rows:", *relevant[:4], sep="\n")
        if require and (result.returncode != 0 or not py_count or not native_count or not hybrid_count):
            failed.append(label)
    assert not failed, failed

