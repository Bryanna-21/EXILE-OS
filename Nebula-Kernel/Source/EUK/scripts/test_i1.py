#!/usr/bin/env python3
"""I1 host tests (production G1/G2/G3/I1 sources) and a no_std warnings-denied check."""
import pathlib
import subprocess
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import i1_common as c  # noqa: E402

with tempfile.TemporaryDirectory(prefix="euk-i1-") as t:
    work = pathlib.Path(t)
    exe = c.build_test(work)
    listed = subprocess.run([str(exe), "--list", "--format=terse"], check=True, capture_output=True, text=True).stdout.splitlines()
    n = sum(1 for l in listed if l.endswith(": test"))
    if n < 30:
        raise SystemExit(f"I1 regression guard: expected >= 30 tests, found {n}")
    r = subprocess.run([str(exe), "--test-threads=1"], capture_output=True, text=True)
    print(r.stdout, end="")
    if r.returncode:
        print(r.stderr, end="")
        raise SystemExit("I1 host tests FAILED")
    c.check_no_std(work)
print(f"I1 host tests passed ({n} tests) and no_std metadata check passed (-D warnings).")
