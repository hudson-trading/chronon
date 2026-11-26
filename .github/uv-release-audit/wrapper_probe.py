import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import chronon

uv = os.environ["AUDIT_UV"]
version = os.environ["AUDIT_PYTHON"]
cli = shutil.which("chronon")
assert cli is not None
privilege = ["sudo", "-n", "-E"] if sys.platform == "darwin" else []
run = [uv, "run", "--no-config", "--no-project", "--managed-python", "--python", version]
with tempfile.TemporaryDirectory(prefix="chronon-uv-wrapper-") as root:
    root = Path(root)
    script = root / "target.py"
    script.write_text(
        "import time\n"
        "def uv_wrapper_audit_frame():\n"
        "    print('WORKLOAD START', flush=True)\n"
        "    until=time.monotonic()+2.2\n"
        "    while time.monotonic()<until: sum(range(4000))\n"
        "    print('WORKLOAD END', flush=True)\n"
        "uv_wrapper_audit_frame()\n"
    )
    standalone = subprocess.run([*run, "python", str(script)], capture_output=True, text=True, timeout=20)
    assert standalone.returncode == 0 and "WORKLOAD END" in standalone.stdout, standalone
    print("Standalone uv run passed")
    python = subprocess.check_output([uv, "python", "find", "--managed-python", version], text=True).strip()
    cases = [
        ("outer-uv", ["-d", "1s"], [sys.executable, script], False),
        ("resolved-interpreter", ["-d", "1s"], [python, script], False),
        ("nested-uv-timed", ["-d", "1s"], [*run, "python", script], False),
        ("nested-uv-until-exit", [], [*run, "python", script], False),
        ("nested-uv-process-tree", ["--subprocesses", "--merge"], [*run, "python", script], False),
        ("nested-uv-no-sync", [], [*run, "--no-sync", "python", script], False),
        ("uv-run-chronon", ["-d", "1s"], ["python", script], True),
    ]
    cases += [
        ("cold-nested-uv-timed", ["-d", "1s"], [*run, "python", script], False),
        ("cold-nested-uv-until-exit", [], [*run, "python", script], False),
        ("cold-nested-uv-process-tree", ["--subprocesses", "--merge"], [*run, "python", script], False),
    ]
    if "--cold-only" in sys.argv:
        cases = [case for case in cases if case[0].startswith("cold-")]
    for name, options, target, launch_with_uv in cases:
        environment = os.environ.copy()
        if name.startswith("cold-"):
            environment["UV_CACHE_DIR"] = str(root / f"{name}-cache")
        output = root / f"{name}.bin"
        tool = [*run, "--with", "chronon-profiler==0.17.1", "chronon"] if launch_with_uv else [cli]
        command = [
            *privilege, *tool, "run", "-r", "100", "-f", "binary",
            "-o", str(output), *options, "--", *(str(arg) for arg in target),
        ]
        start = time.monotonic()
        try:
            result = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=20, env=environment)
        except subprocess.TimeoutExpired as error:
            print(json.dumps({"case": name, "timeout": True, "output": str(error.stdout)}))
            continue
        samples = hits = 0
        examples = []
        if output.is_file() and output.stat().st_size > 0:
            profile = chronon.read_profile(str(output))
            samples = profile.sample_count
            examples = list(dict.fromkeys(frame.function for sample in profile for frame in sample))[:15]
            hits = sum(any(frame.function == "uv_wrapper_audit_frame" for frame in sample) for sample in profile)
        print(json.dumps({
            "case": name,
            "exit": result.returncode,
            "elapsed": round(time.monotonic() - start, 2),
            "samples": samples,
            "workload_samples": hits,
            "frames": examples,
            "output": result.stdout,
        }), flush=True)

