"""Hold a child before exec to distinguish its profile from the parent's."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile
import time


def waiting_parent():
    os.mkfifo("hold")
    release = subprocess.Popen(["sh", "-c", "sleep 1; : >hold"])
    child = os.posix_spawn(
        sys.executable, [sys.executable, __file__, "child"], os.environ,
        file_actions=[(os.POSIX_SPAWN_OPEN, 0, "hold", os.O_RDONLY, 0)],
    )
    release.wait()
    assert os.waitpid(child, 0)[1] == 0


def child_after_exec():
    time.sleep(2)


if sys.argv[1] == "parent":
    waiting_parent()
elif sys.argv[1] == "child":
    child_after_exec()
else:
    print("ptrace_scope", Path("/proc/sys/kernel/yama/ptrace_scope").read_text().strip())
    print(next(line for line in Path("/proc/self/status").read_text().splitlines() if line.startswith("Seccomp:")))
    with tempfile.TemporaryDirectory() as directory:
        subprocess.run([Path(sys.argv[1]).resolve(), "run", "--subprocesses", "--poll-interval", "50ms",
                        "-o", "parent.svg", "--", sys.executable, Path(__file__).resolve(), "parent"],
                       cwd=directory, check=True, timeout=20)
        parent = Path(directory, "parent.svg")
        assert "waiting_parent" in parent.read_text()
        child, = [p for p in Path(directory).glob("*.svg") if p != parent]
        data = child.read_text()
        assert "child_after_exec" in data and "waiting_parent" not in data
        print("The child profile contains the child's frames without the parent's wait.")
