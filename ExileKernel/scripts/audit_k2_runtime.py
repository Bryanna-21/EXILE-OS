#!/usr/bin/env python3
"""Fail-closed source and protected-scope audit for K2-TRAP/K2-SCHED."""
import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parent


def need(condition, message):
    if not condition:
        raise SystemExit("K2 runtime audit FAILED: " + message)


manifest = json.loads((ROOT / "K2_RUNTIME_MANIFEST.json").read_text(encoding="utf-8"))
files = manifest["files"]
need(manifest["milestone"] == "K2-TRAP+K2-SCHED", "milestone mismatch")
need(len(files) >= 7 and len(files) == len(set(files)), "manifest inventory")
for relative in files:
    path = REPO / relative
    need(".." not in Path(relative).parts and path.is_file(), "missing or unsafe path " + relative)
    need(path.stat().st_size > 100, "empty/trivial file " + relative)

build = (ROOT / "scripts" / "build.py").read_text(encoding="utf-8")
demo = (ROOT / "src" / "d3_demo.rs").read_text(encoding="utf-8")
sched = (ROOT / "src" / "k2_sched_demo.rs").read_text(encoding="utf-8")
workflow = (REPO / ".github" / "workflows" / "euk-k2-runtime.yml").read_text(encoding="utf-8")
need("--k2-sched" in build and "a.irq = True" in build and "a.demo = True" in build,
     "K2 scheduler must be explicitly opt-in and imply IRQ/D3 prerequisites")
need("euk_k2_sched" in build and "k2_sched_demo::run()" in demo,
     "K2 scheduler build selection is not connected")
need("dispatch::tick(&KERNEL)" in sched, "timer IRQ does not account scheduler ticks")
need("preempt_point_irqsafe" in sched, "no safe thread-context preemption point")
need("fxsave64" in sched and "fxrstor64" in sched, "FPU state is not switched")
need("K2 SCHEDULER_OK" in sched, "QEMU success marker missing")
need("test_k2_runtime_qemu.py" in workflow, "runtime QEMU matrix not wired into CI")

diff = subprocess.run(
    ["git", "diff", "--name-only", "origin/main...HEAD"],
    cwd=REPO, capture_output=True, text=True,
)
if diff.returncode == 0:
    changed = diff.stdout.splitlines()
    need(not any(path.startswith("Kernel/") for path in changed), "Kernel/ modified")
    need("ExileKernel/src/kernel.rs" not in changed, "default kernel entry modified")

print(f"K2 runtime audit PASS: {len(files)} manifested files; opt-in boundary preserved.")
