#!/usr/bin/env python3
"""Host-side tests for EUK Missions A1, C1 and D1-D3.

These are HOST tests (host rustc, host threads). They do not boot the kernel.
The D3 context-switch cases run the real assembly on the x86-64 host in user
mode; bare-metal behaviour is covered only by scripts/boot_test.py (QEMU).
"""

import os
import pathlib
import shutil
import subprocess
import sys

root = pathlib.Path(__file__).resolve().parents[1]

def rust_path(path: pathlib.Path) -> str:
    """Return a path literal that the selected host rustc can resolve."""
    resolved = path.resolve()
    cygpath = shutil.which("cygpath")
    if cygpath:
        return subprocess.run(
            [cygpath, "-m", str(resolved)],
            check=True,
            capture_output=True,
            text=True,
        ).stdout.strip()
    return resolved.as_posix()

build_dir = pathlib.Path(os.environ.get("EUK_TEST_BUILD", root / "build"))
build_dir.mkdir(parents=True, exist_ok=True)

shared_contract = os.environ.get("EUK_SHARED_INTERRUPT_CONTRACT")
if not shared_contract:
    candidate = root.parents[1] / "Core" / "Interrupts" / "src" / "lib.rs"
    if candidate.is_file():
        shared_contract = str(candidate)
if not shared_contract or not pathlib.Path(shared_contract).is_file():
    raise SystemExit("Missing shared Nebula Interrupts contract for EUK host tests")
shared_interrupt_decl = (
    "#[allow(unused_attributes)]\n"
    f'#[path = "{rust_path(pathlib.Path(shared_contract))}"]\n'
    "pub mod nebula_interrupt_contract;\n"
)
shared_memory_contract = os.environ.get("EUK_SHARED_MEMORY_CONTRACT")
if not shared_memory_contract:
    candidate = root.parents[1] / "Core" / "Memory" / "src" / "contract.rs"
    if candidate.is_file():
        shared_memory_contract = str(candidate)
if not shared_memory_contract or not pathlib.Path(shared_memory_contract).is_file():
    raise SystemExit("Missing shared Nebula Memory contract for EUK host tests")
shared_memory_decl = (
    "#[allow(unused_attributes)]\n"
    f'#[path = "{rust_path(pathlib.Path(shared_memory_contract))}"]\n'
    "pub mod nebula_memory_contract;\n"
)

shared_tlb_decl = (
    f'pub mod e3 {{ pub mod vm {{ #[path = "{rust_path(root / "src/e3/vm/tlb.rs")}"] pub mod tlb; }} }}\n'
)


# Windows rustc appends .exe when the output path has no extension.
# Use the exact executable name for both compilation and launch.
host_exe_suffix = ".exe" if (os.name == "nt" or os.environ.get("MSYSTEM")) else ""

def host_binary(name: str) -> pathlib.Path:
    return build_dir / (name + host_exe_suffix)

# Windows rustc may otherwise fall back to C:\\WINDOWS when TMP/TEMP
# are absent from the Git Bash environment. Give every compiler process
# a writable temporary directory inside the test build directory.
rust_tmp = build_dir / "tmp"
rust_tmp.mkdir(parents=True, exist_ok=True)

cygpath = shutil.which("cygpath")
if cygpath:
    rust_tmp_env = subprocess.run(
        [cygpath, "-w", str(rust_tmp.resolve())],
        check=True,
        capture_output=True,
        text=True,
    ).stdout.strip()
else:
    rust_tmp_env = str(rust_tmp.resolve())

os.environ["TMP"] = rust_tmp_env
os.environ["TEMP"] = rust_tmp_env
os.environ["TMPDIR"] = rust_tmp_env

host_rustc = os.environ.get("EUK_HOST_RUSTC")
gnu_wrapper = root / "build" / "euk-rustc-gnu.sh"

if host_rustc:
    rustc = host_rustc
elif (os.name == "nt" or os.environ.get("MSYSTEM")) and gnu_wrapper.is_file():
    rustc = str(gnu_wrapper)
elif os.name == "nt" or os.environ.get("MSYSTEM"):
    # Git Bash may resolve "rustc" to an MSVC toolchain even when the
    # pinned GNU toolchain is installed. Ask rustup for the exact compiler.
    try:
        rustc = subprocess.run(
            ["rustup", "which", "--toolchain",
             "1.91.1-x86_64-pc-windows-gnu", "rustc"],
            check=True, capture_output=True, text=True,
        ).stdout.strip()
        cygpath = shutil.which("cygpath")
        if cygpath:
            rustc = subprocess.run(
                [cygpath, "-u", rustc],
                check=True, capture_output=True, text=True,
            ).stdout.strip()
    except (FileNotFoundError, subprocess.CalledProcessError):
        rustc = "rustc"
else:
    rustc = "rustc"

# A2's allocator modules depend on one another through crate:: and must
# be compiled together. Keep the independent C3/D3 modules below separate.
modules = (
    "memory",
    "bootinfo",
    "cpu",
    "gdt",
    "idt",
)

for module in modules:
    source = root / "src" / f"{module}.rs"
    binary = host_binary(f"{module}-tests")

    if not source.is_file():
        raise SystemExit(f"Missing test module: {source}")

    print(f"== Host tests: {module}.rs", flush=True)
    test_source = source
    if module == "idt":
        # IDT metadata is now owned by the shared Nebula Interrupts contract.
        # Compile the standalone IDT tests with that exact source module in the crate root.
        wrapper = build_dir / "idt_host_root.rs"
        wrapper.write_text(
            shared_interrupt_decl
            + f'#[path = "{rust_path(source)}"]\npub mod idt;\n',
            encoding="utf-8",
        )
        test_source = wrapper
    subprocess.run(
        [rustc, "--edition=2024", "--test", str(test_source), "-o", str(binary)],
        check=True,
    )
    subprocess.run([str(binary)], check=True)

# Mission A2: these modules share crate-level dependencies and are tested
# together, both as a host test crate and as a warnings-denied no_std library.
a2_modules = (
    "memory", "bootinfo", "range", "memmap_norm",
    "reserve", "early_alloc", "phys_handoff",
    # Mission F3-A: the kernel heap and its transactional frame backing.
    "heap", "heap_backing",
)
a2_decls = "".join(
    f'#[path = "{rust_path(root / "src" / (module + ".rs"))}"]\npub mod {module};\n'
    for module in a2_modules
)
# phys_handoff's production receiver and integration test use the real frame
# allocator plus the E3 allocator-backed frame-source adapter. Declare only
# that E3 leaf module here; importing the entire E3 VM tree would pull unrelated
# page-table dependencies into this focused A2 host-test crate.
a2_decls += (
    f'#[path = "{rust_path(root / "src" / "frame_alloc.rs")}"]\npub mod frame_alloc;\n'
    'pub mod e3 { pub mod vm {\n'
    f'#[path = "{rust_path(root / "src" / "e3" / "vm" / "frame_source.rs")}"]\n'
    'pub mod frame_source;\n} }\n'
)

print("== Host tests: A2 (memory, ranges, reservations, allocator, handoff)", flush=True)
a2_root = build_dir / "a2_host_root.rs"
a2_root.write_text("#![allow(dead_code)]\n" + a2_decls)
subprocess.run(
    [rustc, "--edition=2024", "--test", "-D", "warnings",
     str(a2_root), "-o", str(host_binary("a2-tests"))],
    check=True,
)
subprocess.run([str(host_binary("a2-tests"))], check=True)

print("== no_std compile check: A2 (warnings are errors)", flush=True)
a2_nostd = build_dir / "a2_nostd_root.rs"
a2_nostd.write_text("#![no_std]\n#![deny(warnings)]\n" + a2_decls)
subprocess.run(
    [rustc, "--edition=2024", "--crate-type=lib", "--emit=metadata",
     str(a2_nostd), "-o", str(build_dir / "a2_nostd.rmeta")],
    check=True,
)

# H1: verify that the physical-frame allocator and normalized-map handoff remain wired.
subprocess.run([sys.executable, root / "scripts" / "audit_h1.py"], check=True)

# Mission D1-D3: these modules reference each other through `crate::`, so they
# are compiled under a generated crate root that declares them the way the kernel
# root does. `context` and `switch` are the x86-64 architecture modules. The
# `real_*` and `switch::tests` cases EXECUTE the real context-switch assembly on
# the x86-64 host (user mode, host stacks); the rest are model tests.
d3_modules = {
    "thread": "src/thread.rs",
    "runqueue": "src/runqueue.rs",
    "sched": "src/sched.rs",
    "spin": "src/spin.rs",
    "kstack": "src/kstack.rs",
    "context": "src/arch/x86_64/context.rs",
    "switch": "src/arch/x86_64/switch.rs",
    "kthread": "src/kthread.rs",
    "dispatch": "src/dispatch.rs",
}
decls = "".join(
    f'#[path = "{rust_path(root / path)}"]\npub mod {name};\n' for name, path in d3_modules.items()
)

print("== Host tests: D1-D3 (scheduler, stacks, real context switch)", flush=True)
test_root = build_dir / "d3_host_root.rs"
test_root.write_text(decls)
subprocess.run(
    [rustc, "--edition=2024", "--test", str(test_root), "-o", str(host_binary("d3-tests"))],
    check=True,
)
subprocess.run([str(host_binary("d3-tests"))], check=True)

# Compile-time validation only (nothing executes): the modules must build as
# `#![no_std]` with no warnings, i.e. no std/alloc dependency.
print("== no_std compile check: D1-D3", flush=True)
nostd_root = build_dir / "d3_nostd_root.rs"
nostd_root.write_text("#![no_std]\n" + decls)
subprocess.run(
    [
        rustc, "--edition=2024", "--crate-type=lib", "--emit=metadata",
        "-D", "warnings", str(nostd_root), "-o", str(build_dir / "d3_nostd.rmeta"),
    ],
    check=True,
)

# Mission C3: interrupt layer, controllers, ACPI and timers. These modules reference each other
# through `crate::`, so they are compiled under a generated root. Every hardware access goes
# through a trait with a host fake (PortIo, Msr, Mmio, PhysReader); the real implementations are
# compiled but never executed here. The `cfg(test)` build uses a per-thread fake interrupt flag.
c3_modules = {
    "frame": "src/frame.rs",
    "cpu": "src/cpu.rs",
    "irq": "src/irq.rs",
    "pic": "src/pic.rs",
    "acpi": "src/acpi/mod.rs",
    "apic": "src/apic.rs",
    "ioapic": "src/ioapic.rs",
    "timer": "src/timer.rs",
    "pit": "src/pit.rs",
    "hpet": "src/hpet.rs",
}
c3_decls = shared_interrupt_decl + "".join(
    f'#[path = "{rust_path(root / path)}"]\npub mod {name};\n' for name, path in c3_modules.items()
)

print("== Host tests: C3 (irq, pic, acpi/madt, apic, ioapic, timer, pit, hpet)", flush=True)
c3_root = build_dir / "c3_host_root.rs"
c3_root.write_text(c3_decls)
subprocess.run(
    [rustc, "--edition=2024", "--test", str(c3_root), "-o", str(host_binary("c3-tests"))],
    check=True,
)
subprocess.run([str(host_binary("c3-tests"))], check=True)

print("== no_std compile check: C3 (warnings are errors)", flush=True)
c3_nostd = build_dir / "c3_nostd_root.rs"
c3_nostd.write_text("#![no_std]\n" + c3_decls)
subprocess.run(
    [
        rustc, "--edition=2024", "--crate-type=lib", "--emit=metadata",
        "-D", "warnings", str(c3_nostd), "-o", str(build_dir / "c3_nostd.rmeta"),
    ],
    check=True,
)


# Mission D5: process/address-space/user-mode foundations. This is a separate
# host-test crate so the D5 modules retain their real crate-level names and use
# the actual D1-D3/C3 dependencies. No D5 module is added to kernel.rs here.
d5_modules = {
    # C3 dependencies used by preemption and user-mode support.
    "frame": "src/frame.rs",
    "cpu": "src/cpu.rs",
    "gdt": "src/gdt.rs",
    "irq": "src/irq.rs",
    "timer": "src/timer.rs",
    # D1-D3 scheduler and context-switch dependencies.
    "thread": "src/thread.rs",
    "runqueue": "src/runqueue.rs",
    "sched": "src/sched.rs",
    "spin": "src/spin.rs",
    "kstack": "src/kstack.rs",
    "context": "src/arch/x86_64/context.rs",
    "switch": "src/arch/x86_64/switch.rs",
    "kthread": "src/kthread.rs",
    "dispatch": "src/dispatch.rs",
    # D5 modules; declared at crate root to preserve crate:: references.
    "address_space": "src/d5/address_space.rs",
    "d5_nebula_adapter": "src/d5/nebula_adapter.rs",
    "elf": "src/d5/elf.rs",
    "preempt": "src/d5/preempt.rs",
    "process": "src/d5/process.rs",
    "sync": "src/d5/sync.rs",
    "tls": "src/d5/tls.rs",
    "usermode": "src/d5/usermode.rs",
}
d5_decls = shared_interrupt_decl + shared_memory_decl + shared_tlb_decl + "".join(
    f'#[path = "{rust_path(root / path)}"]\npub mod {name};\n'
    for name, path in d5_modules.items()
)

print("== Host tests: D5 (address spaces, ELF, preemption, processes, sync, TLS, user mode)", flush=True)
d5_root = build_dir / "d5_host_root.rs"
d5_root.write_text(d5_decls)
subprocess.run(
    [rustc, "--edition=2024", "--test", str(d5_root), "-o", str(host_binary("d5-tests"))],
    check=True,
)
subprocess.run([str(host_binary("d5-tests"))], check=True)

# Compile-time validation only. This does not activate address spaces, syscall
# entry, or ring-3 execution. Hardware-specific instructions are compiled only.
print("== no_std compile check: D5 (warnings are errors)", flush=True)
d5_nostd = build_dir / "d5_nostd_root.rs"
d5_nostd.write_text("#![no_std]\n" + d5_decls)
subprocess.run(
    [
        rustc, "--edition=2024", "--crate-type=lib", "--emit=metadata",
        "-D", "warnings", str(d5_nostd), "-o", str(build_dir / "d5_nostd.rmeta"),
    ],
    check=True,
)


# Mission A4-A5: bounded FDT, CPU topology and page-permission foundations.
# These modules are independently testable and must also compile without std/alloc.
a4a5_modules = ("fdt", "topology", "page_perms")

for module in a4a5_modules:
    source = root / "src" / f"{module}.rs"
    binary = host_binary(f"a4a5-{module}-tests")

    if not source.is_file():
        raise SystemExit(f"Missing A4-A5 module: {source}")

    print(f"== Host tests: A4-A5 {module}.rs", flush=True)
    subprocess.run(
        [rustc, "--edition=2024", "--test", "-D", "warnings",
         str(source), "-o", str(binary)],
        check=True,
    )
    subprocess.run([str(binary)], check=True)

a4a5_decls = "".join(
    f'#[path = "{rust_path(root / "src" / (module + ".rs"))}"]' + chr(10)
    + f"pub mod {module};" + chr(10)
    for module in a4a5_modules
)

print("== no_std compile check: A4-A5 (warnings are errors)", flush=True)
a4a5_nostd = build_dir / "a4a5_nostd_root.rs"
a4a5_nostd.write_text(
    "#![no_std]" + chr(10) + "#![deny(warnings)]" + chr(10) + a4a5_decls,
    encoding="utf-8",
)
subprocess.run(
    [rustc, "--edition=2024", "--crate-type=lib", "--emit=metadata",
     "-D", "warnings", str(a4a5_nostd), "-o", str(build_dir / "a4a5_nostd.rmeta")],
    check=True,
)

print("A4-A5 HOST TESTS AND no_std COMPILE CHECK PASSED", flush=True)

print("ALL A1 + C1 + C3 + D1-D3 + D5 + A4-A5 HOST TESTS AND no_std CHECKS PASSED", flush=True)


# Mission D6: namespaced capability, IPC, transfer, wait, service and driver tests.
# D5 modules remain at crate root; D6 modules are isolated under crate::d6.
d6_modules = (
    "capability", "object", "handle", "ipc", "ipc_message",
    "ipc_endpoint", "ipc_transfer", "ipc_wait", "service", "driver",
)
d6_decl = "pub mod d6 {\n" + "".join(
    f'    #[path = "{rust_path(root / "src/d6" / (name + ".rs"))}"]\n'
    f'    pub mod {name};\n'
    for name in d6_modules
) + "}\n"
d6_decls = d5_decls + d6_decl

print("== Host tests: D6 (namespaced; includes D5 dependencies)", flush=True)
d6_root = build_dir / "d6_host_root.rs"
d6_root.write_text(d6_decls)
subprocess.run(
    [rustc, "--edition=2024", "--test", str(d6_root),
     "-o", str(host_binary("d6-tests"))],
    check=True,
)
subprocess.run(
    [str(host_binary("d6-tests"))],
    check=True,
    env={**os.environ, "RUST_MIN_STACK": "67108864"},
)

print("== no_std compile check: D6 + D5 dependencies", flush=True)
d6_nostd = build_dir / "d6_nostd_root.rs"
d6_nostd.write_text("#![no_std]\n" + d6_decls)
subprocess.run(
    [
        rustc, "--edition=2024", "--crate-type=lib", "--emit=metadata",
        "-D", "warnings", str(d6_nostd),
        "-o", str(build_dir / "d6_nostd.rmeta"),
    ],
    check=True,
)
print("D6 host tests and no_std compilation passed.", flush=True)



# Mission U1: run before the concurrency-heavy C5 group so a flaky host-thread
# test cannot prevent the independent UEFI loader and ABI checks from executing.
# Mission U1: pinned UEFI kernel build
subprocess.run([sys.executable, root / "scripts" / "test_u1.py"], check=True,
               env={**os.environ, "EUK_HOST_RUSTC": rustc})
print("MISSION U1 HOST TESTS PASSED", flush=True)

# Mission C5: SMP foundations. The smp modules keep their real crate-level dependencies
# (irq, apic, acpi, gdt, stacks, e3 VM TLB trait). Tests that use several threads model CPUs;
# they exercise the real protocols (ticket locks, mailboxes, shootdown acks, AP startup state
# machine) under real concurrency, but they are HOST-MODEL tests, not hardware validation: the
# QEMU SMP runs in boot_test.py are the hardware evidence.
c5_modules = {
    "frame": "src/frame.rs",
    "cpu": "src/cpu.rs",
    "gdt": "src/gdt.rs",
    "irq": "src/irq.rs",
    "apic": "src/apic.rs",
    "acpi": "src/acpi/mod.rs",
    "idt": "src/idt.rs",
    "stacks": "src/stacks.rs",
    "page_perms": "src/page_perms.rs",
    "frame_alloc": "src/frame_alloc.rs",
    "h2": "src/h2/mod.rs",
    "virt_addr": "src/virt_addr.rs",
    "e3": "src/e3/mod.rs",
    "smp": "src/smp/mod.rs",
}
# Only the new smp modules are held to -D warnings; the older C1-E3 dependencies are compiled
# unchanged (they are checked by their own groups).
c5_decls = "#![allow(dead_code)]\n" + shared_interrupt_decl + shared_memory_decl + shared_tlb_decl + "".join(
    ("" if name == "smp" else "#[allow(warnings)]\n")
    + f'#[path = "{rust_path(root / path)}"]\npub mod {name};\n'
    for name, path in c5_modules.items()
)

print("== Host tests: C5 (SMP: per-CPU, topology, LAPIC, IPI, startup, locks, shootdown, FPU, preempt, timer, MSI)", flush=True)
c5_root = build_dir / "c5_host_root.rs"
c5_root.write_text(c5_decls)
subprocess.run(
    [rustc, "--edition=2024", "--test", str(c5_root), "-o", str(host_binary("c5-tests"))],
    check=True,
)
# The e3 page-table tests (compiled in as a dependency of the shootdown adapter) need more than the
# default 2 MiB test-thread stack in a debug build.
subprocess.run([str(host_binary("c5-tests"))], check=True, env={**os.environ, "RUST_MIN_STACK": str(16 * 1024 * 1024)})

print("== no_std compile check: C5 (warnings are errors)", flush=True)
c5_nostd = build_dir / "c5_nostd_root.rs"
c5_nostd.write_text("#![no_std]\n" + c5_decls)
subprocess.run(
    [
        rustc, "--edition=2024", "--crate-type=lib", "--emit=metadata",
        "-D", "warnings", str(c5_nostd), "-o", str(build_dir / "c5_nostd.rmeta"),
    ],
    check=True,
)
print("C5 host tests and no_std compilation passed.", flush=True)


# Mission F: virtual-memory foundations. Use the real kernel modules and
# crate-root names so crate:: imports resolve exactly as they do in the kernel.
# These are host tests only; Mission F deliberately does not activate CR3.
mission_f_modules = (
    ("frame_alloc", root / "src" / "frame_alloc.rs"),
    ("h2", root / "src" / "h2" / "mod.rs"),
    ("virt_addr", root / "src" / "virt_addr.rs"),
    ("page_perms", root / "src" / "page_perms.rs"),
    ("e3", root / "src" / "e3" / "mod.rs"),
    ("e4", root / "src" / "e4" / "mod.rs"),
)

mission_f_decls = "".join(
    f'#[path = "{rust_path(source)}"]\npub mod {name};\n'
    for name, source in mission_f_modules
)

print("== Host tests: Mission F (virtual-memory foundations)", flush=True)
mission_f_root = build_dir / "mission_f_host_root.rs"
mission_f_root.write_text(
    "#![allow(unused_imports, unused_attributes)]\n" + mission_f_decls,
    encoding="utf-8",
)
mission_f_binary = host_binary("mission-f-vm-tests")
subprocess.run(
    [rustc, "--edition=2024", "--test", str(mission_f_root),
     "-o", str(mission_f_binary)],
    check=True,
)
subprocess.run(
    [str(mission_f_binary), "--test-threads=1"],
    check=True,
    env={**os.environ, "RUST_MIN_STACK": "16777216"},
)

# Mission F2 (transactional VM / failure recovery): the failure-injection modules
# must actually be part of the run. Guard against them silently dropping out of the
# build (an unwired `mod tests;` compiles and "passes" with zero tests).
listed = subprocess.run(
    [str(mission_f_binary), "--list", "--format=terse"],
    check=True,
    capture_output=True,
    text=True,
    env={**os.environ, "RUST_MIN_STACK": "16777216"},
).stdout.splitlines()
f2_counts = {}
for module in ("table_store", "map", "huge_page", "unmap", "hardware", "boot_selftest"):
    prefix = f"e3::vm::mission_f::tests::{module}::"
    f2_counts[module] = sum(1 for line in listed if line.startswith(prefix))
    if f2_counts[module] == 0:
        raise SystemExit(f"Mission F2 failure-injection module '{module}' ran no tests")
print("Mission F2 failure-injection tests listed: " + ", ".join(f"{k}={v}" for k, v in f2_counts.items()), flush=True)

# Mission F3 (hardware-backed inactive address space): the engine and integration
# tests, the fault-injection wrappers and the inactive-root TLB adapter must be part of
# the run. These are host-model tests, NOT QEMU or hardware validation.
f3_counts = {}
for label, prefix in (
    ("hw_selftest", "e3::vm::mission_f::tests::hw_selftest::"),
    ("integration", "e3::vm::mission_f::tests::integration::"),
    ("fault_inject", "e3::vm::mission_f::fault_inject::tests::"),
    ("inactive_root_tlb", "e3::vm::mission_f::inactive_tlb::tests::"),
    ("hardware_backend", "e3::vm::mission_f::tests::hardware::"),
    ("protect", "e3::vm::mission_f::tests::protect::"),
    ("fault_sweep_model", "e3::vm::mission_f::tests::sweep_model::"),
    ("huge_model", "e3::vm::mission_f::tests::huge_model::"),
    ("root_policy", "e3::vm::mission_f::tests::root_policy::"),
    ("h2_frame_source", "e3::vm::h2_frame_source::tests::"),
    ("h2_provider", "e3::vm::h2_provider::tests::"),
):
    f3_counts[label] = sum(1 for line in listed if line.startswith(prefix))
    if f3_counts[label] == 0:
        raise SystemExit(f"Mission F3 module '{label}' ran no tests")
print("Mission F3 host tests listed: " + ", ".join(f"{k}={v}" for k, v in f3_counts.items()), flush=True)
# Mission F4 (address-space layer over the F3 VM): every F4 test group must really run.
f4_counts = {}
for label, prefix in (
    ("integration", "e4::tests::"),
    ("fault_sweep_model", "e4::tests::hardware_model::"),
    ("canonical", "e4::canonical::tests::"),
    ("permissions", "e4::permissions::tests::"),
    ("identity", "e4::identity::tests::"),
    ("lifecycle", "e4::lifecycle::tests::"),
    ("region", "e4::region::tests::"),
    ("region_tree", "e4::region_tree::tests::"),
    ("region_ops", "e4::region_ops::tests::"),
    ("region_policy", "e4::region_policy::tests::"),
    ("guard", "e4::guard::tests::"),
    ("page_table_entry", "e4::page_table_entry::tests::"),
    ("tlb", "e4::tlb::tests::"),
    ("tlb_generation", "e4::tlb_generation::tests::"),
    ("fault_context", "e4::fault_context::tests::"),
    ("fault", "e4::fault::tests::"),
    ("activation", "e4::activation::tests::"),
):
    f4_counts[label] = sum(
        1 for line in listed
        if line.startswith(prefix)
        and not (
            label == "integration"
            and line.startswith("e4::tests::hardware_model::")
        )
    )
    if f4_counts[label] == 0:
        raise SystemExit(f"Mission F4 test group '{label}' ran no tests")
print("Mission F4 host tests listed: " + ", ".join(f"{k}={v}" for k, v in f4_counts.items()), flush=True)
print("== F4 static guards", flush=True)
subprocess.run([sys.executable, str(root / "scripts" / "test_f4_guards.py")], check=True)
print("== F3 build-configuration and no-CR3 guards", flush=True)
subprocess.run([sys.executable, str(root / "scripts" / "test_f3_config.py")], check=True)

print("== no_std compile check: Mission F (warnings are errors)", flush=True)
mission_f_nostd_decls = "".join(
    (
        "#[allow(dead_code)]\n"
        if name == "frame_alloc" else
        "#[allow(unused_attributes)]\n"
        if name == "virt_addr" else ""
    )
    + f'#[path = "{rust_path(source)}"]\npub mod {name};\n'
    for name, source in mission_f_modules
)
mission_f_nostd = build_dir / "mission_f_nostd_root.rs"
mission_f_nostd.write_text(
    "#![no_std]\n#![deny(warnings)]\n" + mission_f_nostd_decls,
    encoding="utf-8",
)
subprocess.run(
    [rustc, "--edition=2024", "--crate-type=lib", "--emit=metadata",
     "-D", "warnings", str(mission_f_nostd),
     "-o", str(build_dir / "mission_f_nostd.rmeta")],
    check=True,
)

print("MISSION F HOST TESTS AND no_std COMPILE CHECK PASSED", flush=True)

# Mission G1: native PCI configuration/discovery/registration host tests and no_std check.
subprocess.run([sys.executable, root / "scripts/test_pci.py"], check=True,
               env={**os.environ, "EUK_HOST_RUSTC": rustc})

# Mission G2: PCI resource ownership, MMIO mapping and DMA safety contracts.
subprocess.run([sys.executable, root / "scripts/test_g2.py"], check=True,
               env={**os.environ, "EUK_HOST_RUSTC": rustc})

# Mission G3: capability parsing, MSI/MSI-X geometry, binding and policy.
subprocess.run([sys.executable, root / "scripts/test_g3.py"], check=True,
               env={**os.environ, "EUK_HOST_RUSTC": rustc})
subprocess.run([sys.executable, root / "scripts/audit_g3.py"], check=True)

# Mission G4: strict ELF64 parsing and process-image tests.
subprocess.run([sys.executable, root / "scripts/audit_g4.py"], check=True)
subprocess.run([sys.executable, root / "scripts/test_g4.py"], check=True, env={**os.environ, "EUK_HOST_RUSTC": rustc})
