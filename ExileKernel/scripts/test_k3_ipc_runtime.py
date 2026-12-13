#!/usr/bin/env python3
"""Host-test D6 IPC blocking/wake behavior through the K3 process-owned facade."""
from pathlib import Path
import os
import shutil
import subprocess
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
    "address_space": "src/d5/address_space.rs",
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
        "pub mod g4 { pub mod image { pub struct ExecutableImage { pub loaded: crate::elf::LoadedImage } } }\\n"
        "pub mod k3 {\n"
        f'  #[path = "{rust_path(ROOT / "src/k3/ipc_runtime.rs")}"] pub mod ipc_runtime;\n'
        f'  #[path = "{rust_path(ROOT / "src/k3/process_manager.rs")}"] pub mod process_manager;\n'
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
        print("== D6 IPC host model tests", flush=True)
        subprocess.run(
            [str(binary), "d6::", "--test-threads=1"],
            check=True,
            env={**os.environ, "RUST_MIN_STACK": str(64 * 1024 * 1024)},
        )
        print("== D5 process lifecycle tests", flush=True)
        subprocess.run(
            [str(binary), "process::tests", "--test-threads=1"],
            check=True,
            env={**os.environ, "RUST_MIN_STACK": str(64 * 1024 * 1024)},
        )
        print("== K3 process-manager facade tests", flush=True)
        subprocess.run(
            [str(binary), "k3::process_manager::tests", "--test-threads=1"],
            check=True,
            env={**os.environ, "RUST_MIN_STACK": str(64 * 1024 * 1024)},
        )
        print("== K3 process-owned IPC facade tests", flush=True)
        subprocess.run(
            [str(binary), "k3::ipc_runtime::", "--test-threads=1"],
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


if __name__ == "__main__":
    main()
