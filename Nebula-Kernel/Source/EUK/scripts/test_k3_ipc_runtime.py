#!/usr/bin/env python3
"""Host-test D6 IPC blocking/wake behavior through the K3 process-owned facade."""
from pathlib import Path
import os
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
MODULES = {
    "frame": "src/frame.rs",
    "cpu": "src/cpu.rs",
    "gdt": "src/gdt.rs",
    "irq": "src/irq.rs",
    "timer": "src/timer.rs",
    "thread": "src/thread.rs",
    "runqueue": "src/runqueue.rs",
    "sched": "src/sched.rs",
    "spin": "src/spin.rs",
    "kstack": "src/kstack.rs",
    "context": "src/arch/x86_64/context.rs",
    "switch": "src/arch/x86_64/switch.rs",
    "kthread": "src/kthread.rs",
    "dispatch": "src/dispatch.rs",
    "nebula_interrupt_contract": "../../Core/Interrupts/src/lib.rs",
    "nebula_memory_contract": "../../Core/Memory/src/contract.rs",
    "address_space": "src/d5/address_space.rs",
    "d5_nebula_adapter": "src/d5/nebula_adapter.rs",
    "elf": "src/d5/elf.rs",
    "preempt": "src/d5/preempt.rs",
    "process": "src/d5/process.rs",
    "sync": "src/d5/sync.rs",
    "tls": "src/d5/tls.rs",
    "usermode": "src/d5/usermode.rs",
    "d6": "src/d6/mod.rs",
}


def rust_path(path: Path) -> str:
    resolved = path.resolve()
    cygpath = shutil.which("cygpath")
    if cygpath:
        return subprocess.run(
            [cygpath, "-m", str(resolved)],
            check=True, capture_output=True, text=True,
        ).stdout.strip()
    return resolved.as_posix()


def main() -> None:
    rustc = os.environ.get("EUK_HOST_RUSTC") or shutil.which("rustc")
    if not rustc:
        raise SystemExit("rustc not found; activate the pinned Rust 1.91.1 toolchain")
    version = subprocess.run([rustc, "-vV"], check=True, capture_output=True, text=True).stdout
    host = next((line.split(":", 1)[1].strip() for line in version.splitlines()
                 if line.startswith("host: ")), None)
    if not host:
        raise SystemExit("Unable to determine rustc host target")

    declarations = "".join(
        f'#[path = "{rust_path(ROOT / path)}"] pub mod {name};\n'
        for name, path in MODULES.items()
    )
    declarations += (
        "pub mod e3 { pub mod vm {\n"
        f'  #[path = "{rust_path(ROOT / "src/e3/vm/tlb.rs")}"] pub mod tlb;\n'
        "} }\n"
    )
    declarations += (
        "pub mod k3 {\n"
        f'  #[path = "{rust_path(ROOT / "src/k3/ipc_runtime.rs")}"] pub mod ipc_runtime;\n'
        f'  #[path = "{rust_path(ROOT / "src/k3/address_space_registry.rs")}"] pub mod address_space_registry;\n'
        "}\n"
    )
    with tempfile.TemporaryDirectory(prefix="euk-k3-ipc-") as temporary:
        out = Path(temporary)
        host_root = out / "k3_ipc_host.rs"
        host_root.write_text("#![allow(dead_code, unused_imports)]\n" + declarations, encoding="utf-8")
        binary = out / ("k3-ipc-tests.exe" if os.name == "nt" else "k3-ipc-tests")
        subprocess.run(
            [rustc, "--target", host, "--edition=2024", "--test", str(host_root), "-o", str(binary)],
            check=True,
        )
        listed = subprocess.run(
            [str(binary), "--list", "--format=terse"],
            check=True, capture_output=True, text=True,
        ).stdout.splitlines()
        required_process_tests = (
            "address_space::tests::two_spaces_are_isolated_and_switchable:",
            "process::tests::parent_child_lifecycle_zombie_wait_and_stale_handles:",
            "process::tests::user_fault_terminates_the_process:",
            "process::tests::stress_repeated_creation_and_termination_does_not_leak:",
            "process::tests::concurrent_multi_process_exit_reap_cycles_preserve_accounting:",
            "process::tests::remote_cpu_residency_prevents_process_space_reclamation:",
            "process::tests::remote_tlb_timeout_keeps_process_frames_owned_until_retry_acknowledges:",
        )
        for name in required_process_tests:
            if not any(line.startswith(name) for line in listed):
                raise SystemExit("missing K3 multi-process regression: " + name)

        print("== D5 independent address-space isolation tests", flush=True)
        subprocess.run(
            [str(binary), "address_space::", "--test-threads=1"],
            check=True,
            env={**os.environ, "RUST_MIN_STACK": str(64 * 1024 * 1024)},
        )
        print("== D5 process lifecycle and reclamation tests", flush=True)
        subprocess.run(
            [str(binary), "process::", "--test-threads=1"],
            check=True,
            env={**os.environ, "RUST_MIN_STACK": str(64 * 1024 * 1024)},
        )

        print("== D6 IPC host model tests", flush=True)
        subprocess.run(
            [str(binary), "d6::", "--test-threads=1"],
            check=True,
            env={**os.environ, "RUST_MIN_STACK": str(64 * 1024 * 1024)},
        )
        print("== K3 process-owned IPC facade tests", flush=True)
        subprocess.run(
            [str(binary), "k3::ipc_runtime::", "--test-threads=1"],
            check=True,
            env={**os.environ, "RUST_MIN_STACK": str(64 * 1024 * 1024)},
        )

        print("== K3 D5 address-space binding registry tests", flush=True)
        subprocess.run(
            [str(binary), "k3::address_space_registry::", "--test-threads=1"],
            check=True,
            env={**os.environ, "RUST_MIN_STACK": str(64 * 1024 * 1024)},
        )

        nostd_root = out / "k3_ipc_nostd.rs"
        nostd_root.write_text(
            "#![no_std]\n#![allow(dead_code, unused_imports)]\n" + declarations,
            encoding="utf-8",
        )
        print("== K3/D6 IPC no_std metadata compile", flush=True)
        subprocess.run(
            [rustc, "--target", host, "--edition=2024", "--crate-type=lib",
             "--emit=metadata", str(nostd_root), "-o", str(out / "k3-ipc.rmeta")],
            check=True,
        )
    print("K3 process-owned IPC host tests and no_std compile passed.", flush=True)

    # The K3 integration workflow is the existing base-branch CI entry point for this PR.
    # When the opt-in K-SERVICE manifest is present, include its independent supervisor
    # tests, fail-closed audit and no_std compile in that same required validation run.
    if (ROOT / "K_SERVICE_MANIFEST.json").is_file():
        print("== K-SERVICE source audit and supervisor host tests", flush=True)
        subprocess.run([sys.executable, str(ROOT / "scripts" / "audit_k_service.py")], check=True)
        subprocess.run([sys.executable, str(ROOT / "scripts" / "test_k_service.py")], check=True)
        with tempfile.TemporaryDirectory(prefix="euk-k-service-build-") as service_td:
            subprocess.run(
                [sys.executable, str(ROOT / "scripts" / "build.py"),
                 "--k-service", "--output", str(Path(service_td) / "image")],
                cwd=ROOT, check=True,
            )


if __name__ == "__main__":
    main()
