#!/usr/bin/env python3
"""G5 host tests and no_std metadata compile against the real D5 interfaces.

Host tests are model tests only. They do not exercise SYSCALL MSRs, privilege transitions,
TSS updates, page-fault containment, or QEMU hardware behavior.
"""
import os
import pathlib
import subprocess

root = pathlib.Path(__file__).resolve().parents[1]
repo = root.parents[2]
out = pathlib.Path(os.environ.get("EUK_TEST_BUILD", root / "build/g5"))
out.mkdir(parents=True, exist_ok=True)
rustc = os.environ.get("EUK_HOST_RUSTC", "rustc")
if os.environ.get("MSYSTEM") and len(rustc) >= 3 and rustc[1:3] == ":\\\\":
    rustc = subprocess.check_output(["cygpath", "-u", rustc], text=True).strip()
host_target = os.environ.get("EUK_HOST_TARGET", "")
if not host_target:
    version = subprocess.check_output([rustc, "-vV"], text=True)
    host_line = next((line for line in version.splitlines() if line.startswith("host: ")), None)
    if host_line is None:
        raise SystemExit("Unable to determine rustc host target; set EUK_HOST_TARGET explicitly")
    host_target = host_line.split(":", 1)[1].strip()

target_args = ["--target", host_target]

# Give rustc a writable Windows temp directory even when invoked independently.
rust_tmp = out / "rust-tmp"
rust_tmp.mkdir(parents=True, exist_ok=True)
if os.environ.get("MSYSTEM"):
    rust_tmp_env = subprocess.check_output(
        ["cygpath", "-w", str(rust_tmp.resolve())], text=True
    ).strip()
else:
    rust_tmp_env = str(rust_tmp.resolve())

os.environ["TMP"] = rust_tmp_env
os.environ["TEMP"] = rust_tmp_env
os.environ["TMPDIR"] = rust_tmp_env

mods = {
    "frame": "src/frame.rs", "cpu": "src/cpu.rs", "gdt": "src/gdt.rs",
    "irq": "src/irq.rs", "timer": "src/timer.rs", "thread": "src/thread.rs",
    "runqueue": "src/runqueue.rs", "sched": "src/sched.rs", "spin": "src/spin.rs",
    "kstack": "src/kstack.rs", "context": "src/arch/x86_64/context.rs",
    "switch": "src/arch/x86_64/switch.rs", "kthread": "src/kthread.rs",
    "dispatch": "src/dispatch.rs", "address_space": "src/d5/address_space.rs",
    "d5_nebula_adapter": "src/d5/nebula_adapter.rs",
    "elf": "src/d5/elf.rs", "preempt": "src/d5/preempt.rs",
    "process": "src/d5/process.rs", "sync": "src/d5/sync.rs",
    "tls": "src/d5/tls.rs", "usermode": "src/d5/usermode.rs",
}

def rust_path(path: pathlib.Path) -> str:
    resolved = path.resolve()
    if os.name == "nt":
        return resolved.as_posix()
    return subprocess.check_output(["cygpath", "-m", str(resolved)], text=True).strip() if os.environ.get("MSYSTEM") else resolved.as_posix()


shared_decls = (
    f'#[allow(unused_attributes)]\n#[path = "{rust_path(repo / "Nebula-Kernel/Core/Interrupts/src/lib.rs")}"]\npub mod nebula_interrupt_contract;\n'
    f'#[allow(unused_attributes)]\n#[path = "{rust_path(repo / "Nebula-Kernel/Core/Memory/src/contract.rs")}"]\npub mod nebula_memory_contract;\n'
    f'pub mod e3 {{ pub mod vm {{ #[path = "{rust_path(root / "src/e3/vm/tlb.rs")}"] pub mod tlb; }} }}\n'
)

decls = shared_decls + "".join(
    f'#[path = "{rust_path(root / path)}"]\npub mod {name};\n'
    for name, path in mods.items()
)
# D6 is compiled alongside G5 so the real IPC syscall handlers are tested.
d6_modules = (
    "capability", "object", "handle", "ipc", "ipc_message", "ipc_endpoint",
    "ipc_transfer", "ipc_wait", "service", "driver",
)
decls += "pub mod d6 {\n" + "".join(
    f'    #[path = "{rust_path(root / "src/d6" / (name + ".rs"))}"]\n    pub mod {name};\n'
    for name in d6_modules
) + "}\n"
decls += f'#[path = "{rust_path(root / "src/g5/mod.rs")}"]\npub mod g5;\n'

host_root = out / "g5_host_root.rs"
host_root.write_text("#![allow(dead_code,unused_imports)]\n" + decls, encoding="utf-8")
windows_compiler = os.name == "nt" or rustc.lower().endswith(".exe") or host_target.endswith(("windows-gnu", "windows-msvc"))
host_bin = out / ("g5-tests.exe" if windows_compiler else "g5-tests")
print("== G5 host tests (policy, ABI, ownership adapters, user-copy, audit)", flush=True)
subprocess.run([rustc, *target_args, "--edition=2024", "--cfg", "euk_d6", "--test", str(host_root), "-o", str(host_bin)], check=True)
host_result = subprocess.run(
    [str(host_bin), "--test-threads=1"],
    check=False,
    capture_output=True,
    text=True,
    env={**os.environ, "RUST_MIN_STACK": "16777216"},
)
if host_result.returncode != 0:
    diagnostic = (
        "G5 host test executable failed: "
        f"returncode={host_result.returncode}; "
        f"stdout={host_result.stdout[-4000:]!r}; "
        f"stderr={host_result.stderr[-4000:]!r}"
    )
    raise SystemExit(diagnostic)
print(host_result.stdout, end="", flush=True)
print(host_result.stderr, end="", flush=True)

nostd_root = out / "g5_nostd_root.rs"
nostd_root.write_text("#![no_std]\n#![allow(dead_code,unused_imports)]\n" + decls, encoding="utf-8")
print("== G5 no_std metadata compile (host target core; not x86_64-unknown-none)", flush=True)
subprocess.run([rustc, *target_args, "--edition=2024", "--cfg", "euk_d6", "--crate-type=lib", "--emit=metadata", str(nostd_root), "-o", str(out / "g5_nostd.rmeta")], check=True)
print("G5 host tests and no_std metadata compilation passed.", flush=True)
