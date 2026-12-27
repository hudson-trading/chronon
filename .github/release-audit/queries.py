"""Use the installed chronon-query with known counts and a fresh recording."""

import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def query(command, *args):
    return json.loads(subprocess.check_output([binary, command, profile, *args], timeout=20))


binary = Path(sys.argv[1]).resolve()
assert subprocess.check_output([binary, "--version"], text=True).strip() == "chronon-query 0.18.0"
with tempfile.TemporaryDirectory() as work:
    profile = Path(shutil.copy(Path(__file__).with_name("counts.bin"), work))
    for sql in ("SELECTé", "WITH$foo", "DELETE FROM frame"):
        result = subprocess.run([binary, "sql", profile, sql], capture_output=True)
        assert result.returncode != 0
        assert not profile.with_suffix(".bin.chrononq").exists()
    assert query("index")["rebuilt"]
    assert not query("index")["rebuilt"]
    assert query("index", "--force")["rebuilt"]
    assert query("manifest")
    assert query("summary")["counts"]["samples"] == 9
    assert [row["samples"] for row in query("top")["rows"]] == [7, 2]
    assert [row["samples"] for row in query("timeline", "--bucket", "2ms")["rows"]] == [2, 2, 2, 2, 1]
    assert query("windows", "--bucket", "2ms")["rows"][0]["top"][0]["samples"] == 1
    rows = query("diff", "--a", "0us..2000us", "--b", "2000us..9000us")["rows"]
    assert [row["delta_percent_points"] for row in rows] == [35.71, -35.71]
    for statement in (
        "SELECT\n SUM(sample_count) AS n FROM sample_run",
        "WITH\tx AS (SELECT SUM(sample_count) AS n FROM sample_run) SELECT * FROM x",
    ):
        assert query("sql", statement)["rows"] == [{"n": 9}]
    for cmd in ("callers", "callees"):
        assert query(cmd, "--frame", "f0")["rows"] == []
    assert sum(row["samples"] for row in query("stacks", "--contains", "f0")["rows"]) == 7
    print("All 11 query commands passed on the reference recording.")

    if len(sys.argv) > 2:
        profile = Path(shutil.copy(sys.argv[2], work))
        counts = query("summary")["counts"]
        assert counts["samples"] == counts["declared_samples"] > 0
        assert sum(row["samples"] for row in query("timeline")["rows"]) == counts["samples"]
        rows = query("top", "--sort", "self-time")["rows"]
        leaf = next(r["frame"]["id"] for r in rows if r["frame"]["function"] == "audit_python_leaf")
        caller = query("callers", "--frame", leaf)["rows"][0]["frame"]["id"]
        assert any(r["frame"]["id"] == leaf for r in query("callees", "--frame", caller)["rows"])
        assert query("stacks", "--contains", leaf)["rows"]
        print("Live profile counts and call relationships passed", counts)
