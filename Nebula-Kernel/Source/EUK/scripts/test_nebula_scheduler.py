#!/usr/bin/env python3
"""Run the real host-testable scheduler suites from EUK and OMNI Batch 7.

This is a conformance *gate*, not a claim that the implementations are equivalent:
the EUK policy suite and OMNI scheduler/context-switch suite run independently.
Ring-0, QEMU and physical-hardware behavior are outside this host test.
"""
from __future__ import annotations

import json
import os
import pathlib
import shlex
import subprocess
import tempfile


ROOT = pathlib.Path(__file__).resolve().parents[1]
REPO = ROOT.parents[2]
OMNI_MANIFEST = REPO / "Nebula-Kernel" / "Source" / "OMNI" / "OMNI-Kernel-Batch-7" / "Cargo.toml"


def command_from_env(name: str, default: str) -> list[str]:
    return shlex.split(os.environ.get(name, default))


def run(args: list[str], *, env: dict[str, str], cwd: pathlib.Path = REPO) -> None:
    print("+", shlex.join(args), flush=True)
    subprocess.run(args, cwd=cwd, env=env, check=True)


def main() -> None:
    rustc = command_from_env("EUK_HOST_RUSTC", "rustc")
    cargo = command_from_env("CARGO", "cargo")
    env = os.environ.copy()

    required = [
        ROOT / "src" / "thread.rs",
        ROOT / "src" / "runqueue.rs",
        ROOT / "src" / "sched.rs",
        ROOT / "src" / "kstack.rs",
        ROOT / "src" / "kthread.rs",
        ROOT / "src" / "spin.rs",
        ROOT / "src" / "dispatch.rs",
        ROOT / "src" / "arch" / "x86_64" / "context.rs",
        ROOT / "src" / "arch" / "x86_64" / "switch.rs",
        OMNI_MANIFEST,
    ]
    missing = [str(path) for path in required if not path.is_file()]
    if missing:
        raise SystemExit("Nebula scheduler conformance inputs missing: " + ", ".join(missing))

    with tempfile.TemporaryDirectory(prefix="nebula-sched-") as temp:
        build = pathlib.Path(temp)
        root_rs = build / "euk_scheduler_host.rs"
        root_rs.write_text(
            "#![allow(dead_code)]\n"
            f'#[path = {json.dumps(str(ROOT / "src" / "thread.rs"))}] pub mod thread;\n'
            f'#[path = {json.dumps(str(ROOT / "src" / "runqueue.rs"))}] pub mod runqueue;\n'
            f'#[path = {json.dumps(str(ROOT / "src" / "sched.rs"))}] pub mod sched;\n'
            f'#[path = {json.dumps(str(ROOT / "src" / "kstack.rs"))}] pub mod kstack;\n'
            f'#[path = {json.dumps(str(ROOT / "src" / "arch" / "x86_64" / "context.rs"))}] pub mod context;\n'
            f'#[path = {json.dumps(str(ROOT / "src" / "arch" / "x86_64" / "switch.rs"))}] pub mod switch;\n'
            f'#[path = {json.dumps(str(ROOT / "src" / "kthread.rs"))}] pub mod kthread;\n'
            f'#[path = {json.dumps(str(ROOT / "src" / "spin.rs"))}] pub mod spin;\n'
            f'#[path = {json.dumps(str(ROOT / "src" / "dispatch.rs"))}] pub mod dispatch;\n',
            encoding="utf-8",
        )

        euk_test = build / "euk-scheduler-tests"
        print("== EUK: compile real thread/runqueue/scheduler modules with their embedded tests", flush=True)
        run(rustc + ["--edition=2024", "--test", str(root_rs), "-o", str(euk_test)], env=env)

        listed = subprocess.run(
            [str(euk_test), "--list"],
            cwd=REPO,
            env=env,
            check=True,
            capture_output=True,
            text=True,
        ).stdout.splitlines()
        euk_count = sum(1 for line in listed if line.strip().endswith(": test"))
        if euk_count < 20:
            raise SystemExit(f"EUK scheduler test registration unexpectedly low: {euk_count}")
        print(f"EUK scheduler tests registered: {euk_count}", flush=True)
        run([str(euk_test), "--test-threads=1"], env=env)

        print("== EUK: no_std compile of the same production scheduler modules", flush=True)
        nostd_rs = build / "euk_scheduler_nostd.rs"
        nostd_rs.write_text(
            "#![no_std]\n#![allow(dead_code)]\n"
            f'#[path = {json.dumps(str(ROOT / "src" / "thread.rs"))}] pub mod thread;\n'
            f'#[path = {json.dumps(str(ROOT / "src" / "runqueue.rs"))}] pub mod runqueue;\n'
            f'#[path = {json.dumps(str(ROOT / "src" / "sched.rs"))}] pub mod sched;\n'
            f'#[path = {json.dumps(str(ROOT / "src" / "kstack.rs"))}] pub mod kstack;\n'
            f'#[path = {json.dumps(str(ROOT / "src" / "arch" / "x86_64" / "context.rs"))}] pub mod context;\n'
            f'#[path = {json.dumps(str(ROOT / "src" / "arch" / "x86_64" / "switch.rs"))}] pub mod switch;\n'
            f'#[path = {json.dumps(str(ROOT / "src" / "kthread.rs"))}] pub mod kthread;\n'
            f'#[path = {json.dumps(str(ROOT / "src" / "spin.rs"))}] pub mod spin;\n'
            f'#[path = {json.dumps(str(ROOT / "src" / "dispatch.rs"))}] pub mod dispatch;\n',
            encoding="utf-8",
        )

        run(
            rustc + [
                "--edition=2024", "--crate-type=lib", "--emit=metadata",
                str(nostd_rs), "-o", str(build / "euk_scheduler.rmeta"),
            ],
            env=env,
        )

        print("== OMNI Batch 7: real scheduler and x86-64 context-switch host tests", flush=True)
        omni_count = subprocess.run(
            cargo + ["test", "--manifest-path", str(OMNI_MANIFEST), "--", "--list"],
            cwd=REPO,
            env=env,
            check=True,
            capture_output=True,
            text=True,
        ).stdout
        registered = sum(1 for line in omni_count.splitlines() if line.strip().endswith(": test"))
        if registered < 20:
            raise SystemExit(f"OMNI Batch 7 test registration unexpectedly low: {registered}")
        print(f"OMNI Batch 7 tests registered: {registered}", flush=True)
        run(cargo + ["test", "--manifest-path", str(OMNI_MANIFEST), "--", "--test-threads=1"], env=env)
        run(cargo + ["check", "--manifest-path", str(OMNI_MANIFEST), "--lib"], env=env)

    print(
        "NEBULA SCHEDULER HOST CONFORMANCE GATE PASSED "
        f"(EUK policy tests={euk_count}; OMNI scheduler/context tests={registered}). "
        "This does not establish EUK dispatch assembly equivalence, ring-0, QEMU, SMP hardware, or physical-hardware acceptance.",
        flush=True,
    )


if __name__ == "__main__":
    main()
