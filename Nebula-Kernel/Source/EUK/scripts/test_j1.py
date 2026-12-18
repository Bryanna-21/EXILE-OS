import pathlib, subprocess, sys, tempfile
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import j1_common as common
with tempfile.TemporaryDirectory(prefix="euk-j1-") as temp:
    work = pathlib.Path(temp)
    exe = common.build_test(work)
    listing = subprocess.run([str(exe), "--list", "--format=terse"], check=True,
                             capture_output=True, text=True).stdout.splitlines()
    count = sum(line.endswith(": test") for line in listing)
    if count < 10:
        raise SystemExit(f"Expected at least 10 J1 Rust tests; found {count}")
    run = subprocess.run([str(exe), "--test-threads=1"], capture_output=True, text=True)
    print(run.stdout, end="")
    if run.returncode:
        print(run.stderr, end="")
        raise SystemExit("J1 host tests FAILED")
    common.check_no_std(work)
print(f"J1 host tests PASS ({count} tests); no_std warnings-denied compile PASS.")
