from importlib.metadata import version
import os
from pathlib import Path
import shutil
import subprocess
import sys
import sysconfig
import tempfile

def gil_enabled():
    probe = getattr(sys, "_is_gil_enabled", None)
    return probe() if probe else None

gil_before_import = gil_enabled()
import chronon
from chronon import _native

assert chronon.__version__ == version("chronon-profiler") == "0.17.1"
assert "site-packages" in Path(_native.__file__).parts, _native.__file__
managed = Path(os.environ["UV_PYTHON_INSTALL_DIR"]).resolve()
base = Path(sys._base_executable).resolve()
assert base.is_relative_to(managed), base
requested = os.environ["AUDIT_PYTHON"]
expects_free_threaded = requested.endswith("t")
assert bool(sysconfig.get_config_var("Py_GIL_DISABLED")) == expects_free_threaded
if expects_free_threaded:
    assert gil_before_import is False
    assert gil_enabled() is False, "Chronon enabled the GIL on free-threaded Python"
print(f"uv-managed CPython {sys.version.split()[0]} ({requested}) at {base}")

cli = shutil.which("chronon") or str(Path(sys.executable).parent / "chronon")
assert subprocess.check_output([cli, "--version"], text=True).strip() == "chronon 0.17.1"

workload_source = """import time
def uv_audit_frame():
    print('READY', flush=True)
    until = time.monotonic() + 3
    while time.monotonic() < until:
        sum(range(2500))
uv_audit_frame()
"""


def check_profile(path):
    profile = chronon.read_profile(str(path))
    assert profile.sample_count > 0
    assert any(
        frame.function == "uv_audit_frame"
        for sample in profile
        for frame in sample
    ), "the Python workload frame is absent"
    return profile.sample_count


def check_python_api():
    with tempfile.TemporaryDirectory(prefix="chronon-uv-api-") as tmp:
        work = Path(tmp)
        script = work / "workload.py"
        script.write_text(workload_source)
        with subprocess.Popen([sys.executable, str(script)], stdout=subprocess.PIPE, text=True) as child:
            try:
                assert child.stdout.readline().strip() == "READY"
                assert chronon.is_python_process(child.pid)
                path = work / "api.bin"
                job = chronon.profile_process(child.pid, str(path), duration_secs=0.45, sample_interval_us=5000)
                result = job.wait(timeout=10)
                assert result.sample_count > 0
                print(f"Python API live attach and profile readback passed ({check_profile(path)} samples)")
            finally:
                if child.poll() is None:
                    child.terminate()


if "--api-only" in sys.argv:
    check_python_api()
    raise SystemExit(0)

from IPython.terminal.interactiveshell import TerminalInteractiveShell
shell = TerminalInteractiveShell.instance()
shell.extension_manager.load_extension("chronon")
assert shell.find_cell_magic("profile")
print("CLI, Python import, and Jupyter extension passed")
if sys.version_info < (3, 13):
    print("Stock Python 3.12 installation passed. Live Python capture needs the Chronon patch.")
    raise SystemExit(0)

with tempfile.TemporaryDirectory(prefix="chronon-uv-cli-") as tmp:
    work = Path(tmp)
    script = work / "workload.py"
    script.write_text(workload_source)
    capture = work / "cli.bin"
    privilege = ["sudo", "-n", "-E"] if sys.platform == "darwin" else []
    subprocess.run([
        *privilege, cli, "run", "-d", "1s", "-r", "120", "-f", "binary", "-o",
        str(capture), "--", sys.executable, str(script),
    ], check=True, timeout=25)
    print(f"CLI launch and profile readback passed ({check_profile(capture)} samples)")
    if requested in {"3.14", "3.15t"}:
        wrapped = work / "wrapped.bin"
        subprocess.run([
            *privilege, cli, "run", "-d", "1s", "-r", "120", "-f", "binary", "-o",
            str(wrapped), "--", os.environ["AUDIT_UV"], "run", "--no-config",
            "--no-project", "--managed-python", "--python", requested, "python", str(script),
        ], check=True, timeout=30)
        print(f"CLI followed a uv run wrapper ({check_profile(wrapped)} samples)")

if sys.platform == "darwin":
    subprocess.run([
        "sudo", "-n", "env", f"UV_PYTHON_INSTALL_DIR={managed}", f"AUDIT_PYTHON={requested}",
        sys.executable, str(Path(__file__).resolve()), "--api-only",
    ], check=True, timeout=25)
else:
    check_python_api()

