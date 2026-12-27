import argparse
import gzip
import json
import os
from pathlib import Path
import queue
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


parser = argparse.ArgumentParser()
parser.add_argument("binary", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("--perf", action="store_true")
parser.add_argument("--replay-only", type=Path)
arguments = parser.parse_args()
binary = arguments.binary.resolve()
output = arguments.output.resolve()
output.mkdir(parents=True, exist_ok=True)
privilege = ["sudo", "-n"] if sys.platform == "darwin" else []
failures = []


def invoke(*args, name, live=False, expected=0):
    completed = subprocess.run(
        [*(privilege if live else []), str(binary), *map(str, args)],
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=35,
    )
    (output / f"{name}.log").write_text(completed.stdout)
    if completed.returncode != expected:
        raise RuntimeError(f"exit {completed.returncode}; {completed.stdout[-1600:]}")
    return completed.stdout


def check(name, function):
    try:
        function()
    except (AssertionError, RuntimeError, OSError, ValueError, subprocess.SubprocessError) as error:
        failures.append(name)
        print(f"FAIL {name}: {error}", flush=True)
    else:
        print(f"PASS {name}", flush=True)


def nonempty(path):
    data = path.read_bytes()
    assert data, f"empty file: {path}"
    return data


def version():
    assert invoke("--version", name="version").strip() == "chronon 0.18.0"


def file_for(name, suffix):
    return output / f"{name}.{suffix}"


def record(path, name, extra=(), command=None):
    invoke("run", "-d", "1.4s", "-r", "110", "-f", "binary", "-o", path,
           *extra, "--", *(command or (sys.executable, workload, "4")),
           name=name, live=True)
    return nonempty(path)


def replay(path, kind, suffix, name, extra=()):
    target = file_for(name, suffix)
    invoke("replay", "-f", kind, "-o", target, *extra, path, name=name)
    data = nonempty(target)
    if kind in {"gecko", "speedscope"}:
        decoded = json.loads(data)
        assert decoded["threads" if kind == "gecko" else "profiles"], name
    elif kind == "pprof":
        data = gzip.decompress(data)
    elif kind == "flamegraph":
        assert b"<svg" in data
    assert data, name
    return data


workload = file_for("workload", "py")
workload.write_text(
    "import sys, time\n"
    "def audit_python_leaf(seconds):\n"
    "    audit_marker = 'chronon-audit-locals'\n"
    "    until = time.monotonic() + seconds\n"
    "    while time.monotonic() < until:\n"
    "        sum(range(2500))\n"
    "    return audit_marker\n"
    "print('READY', flush=True)\n"
    "audit_python_leaf(float(sys.argv[1]))\n"
)
capture = arguments.replay_only or file_for("python-capture", "bin")
check("version", version)
if not arguments.replay_only:
    check("Python launch and compressed capture", lambda: record(capture, "python-capture"))
    raw_capture = file_for("uncompressed", "bin")
    check("uncompressed capture", lambda: record(raw_capture, "uncompressed", ("--binary-compression", "false")))
    check("hybrid capture", lambda: record(file_for("hybrid", "bin"), "hybrid", ("--native",)))
for kind, suffix in (
    ("binary", "bin"), ("flamegraph", "svg"), ("gecko", "json"),
    ("speedscope", "json"), ("chrometrace", "pftrace"),
    ("stackcollapse", "txt"), ("pprof", "pb.gz"),
):
    def check_replay(kind=kind, suffix=suffix):
        data = replay(capture, kind, suffix, f"replay-{kind}")
        if kind in {"flamegraph", "gecko", "speedscope", "stackcollapse", "pprof"}:
            assert b"audit_python_leaf" in data, kind
    check(f"{kind} replay", check_replay)

if arguments.replay_only:
    if failures:
        raise SystemExit(f"{len(failures)} failures: {failures}")
    raise SystemExit(0)


def check_merge():
    merged = file_for("merged", "bin")
    invoke("replay", "--merge", "-f", "binary", "-o", merged, capture, raw_capture, name="merge")
    assert b"audit_python_leaf" in replay(merged, "stackcollapse", "txt", "merge-replay")


def check_attach_and_dump():
    with subprocess.Popen([sys.executable, str(workload), "8"], stdout=subprocess.PIPE, text=True) as child:
        try:
            assert child.stdout.readline().strip() == "READY"
            time.sleep(0.12)
            result = invoke("dump", "--pid", child.pid, "--locals", "--source-context", "2",
                            name="dump-locals", live=True)
            assert "audit_python_leaf" in result and "chronon-audit-locals" in result, result
            structured = invoke("dump", "--pid", child.pid, "--json", "--locals",
                                name="dump-json", live=True)
            assert json.loads(structured)["interpreters"]
            assert "chronon-audit-locals" in structured
            attached = file_for("attach", "bin")
            invoke("run", "--pid", child.pid, "-d", "1.1s", "-r", "90", "-f", "binary",
                   "-o", attached, name="attach", live=True)
            assert b"audit_python_leaf" in replay(attached, "stackcollapse", "txt", "attach-replay")
        finally:
            child.terminate()


def check_native():
    source = file_for("fixture", "c")
    fixture = output / "fixture"
    source.write_text(
        "#include <time.h>\n"
        "__attribute__((noinline)) void audit_native_leaf(void) {\n"
        "  const time_t start = time(0); volatile unsigned long sum = 1;\n"
        "  while (time(0) - start < 5) { for (unsigned i = 0; i < 20000; i++) sum = sum * 7 + i; }\n"
        "}\n"
        "int main(void) { audit_native_leaf(); return 0; }\n"
    )
    subprocess.run(["cc", "-g", "-O1", "-fno-omit-frame-pointer", str(source), "-o", str(fixture)], check=True)
    native = file_for("native", "bin")
    record(native, "native", ("--native-only",), (fixture,))
    assert b"audit_native_leaf" in replay(native, "stackcollapse", "txt", "native-replay")


class PushHandler(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200 if self.path == "/ready" else 404)
        self.end_headers()

    def do_POST(self):
        payload = self.rfile.read(int(self.headers["Content-Length"]))
        pushes.put((self.path, payload))
        self.send_response(200)
        self.end_headers()


pushes = queue.SimpleQueue()


def check_pyroscope():
    with ThreadingHTTPServer(("127.0.0.1", 0), PushHandler) as server:
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            port = server.server_address[1]
            record(file_for("pyroscope", "bin"), "pyroscope", (
                "-f", "pyroscope", "--pyroscope-base-url", f"http://127.0.0.1:{port}",
                "--pyroscope-service-name", "chronon-release-audit",
            ))
            assert not pushes.empty(), "the local receiver got no push"
            path, payload = pushes.get()
            assert "push" in path.lower() and payload
        finally:
            server.shutdown()
            worker.join()


def check_perf():
    perf = file_for("perf", "bin")
    record(perf, "perf", ("--perf", "--kernel", "false"))
    replay(perf, "stackcollapse", "txt", "perf-replay")


def check_signal():
    child = """import os, threading, time
worker = threading.Thread(target=time.sleep, args=(2,))
worker.start()
time.sleep(0.7)
os.setgid(os.getgid())
print("setgid returned", flush=True)
worker.join()
"""
    result = invoke("run", "--blocking", "-r", "200", "-f", "binary",
                    "-o", file_for("signals", "bin"), "--", sys.executable,
                    "-c", child, name="signals", live=True)
    assert "setgid returned" in result


if sys.platform == "linux":
    check("real-time signal delivery during setgid", check_signal)
check("merge two binary profiles", check_merge)
check("live attach and dump locals", check_attach_and_dump)
check("native capture and symbol resolution", check_native)
check("Pyroscope push with local output", check_pyroscope)
if arguments.perf:
    check("Linux perf capture", check_perf)
if failures:
    raise SystemExit(f"{len(failures)} failures: {failures}")
