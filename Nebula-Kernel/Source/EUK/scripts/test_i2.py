#!/usr/bin/env python3
"""I2 host tests over production IRQ/APIC/MSI/G2/G3/I1/I2 sources plus no_std closure."""
import pathlib, subprocess, sys, tempfile
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import i2_common as common

with tempfile.TemporaryDirectory(prefix="euk-i2-") as temp:
    work = pathlib.Path(temp)
    exe = common.build_test(work)
    listing = subprocess.run([str(exe), "--list", "--format=terse"], check=True,
                             capture_output=True, text=True).stdout.splitlines()
    total_tests = sum(line.endswith(": test") for line in listing)
    i2_tests = [line for line in listing if line.startswith("i2::tests::") and line.endswith(": test")]
    if len(i2_tests) < 36:
        raise SystemExit(f"Expected at least 30 I2 unit tests; found {len(i2_tests)}")
    run = subprocess.run([str(exe), "--test-threads=1"], capture_output=True, text=True)
    print(run.stdout, end="")
    if run.returncode:
        print(run.stderr, end="")
        raise SystemExit("I2 production-source host tests FAILED")
    common.check_no_std(work)
print(f"I2 production-source host tests PASS ({len(i2_tests)} I2 tests; {total_tests} total); no_std -D warnings PASS.")
