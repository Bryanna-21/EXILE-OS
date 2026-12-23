#!/usr/bin/env python3
"""Shared host/no_std harness for production I1 and I2 sources plus real IRQ/APIC drivers."""
import os, pathlib, shutil, subprocess
import i1_common as base

ROOT = base.ROOT
REPO = base.REPO
RUSTC = base.RUSTC

def rpath(p):
    return base.rpath(p)

def prelude():
    source = base.prelude()
    start = source.index("pub mod irq {")
    end = source.index("pub mod smp {", start)
    irq = f'''pub mod frame {{
    #[derive(Default)]
    pub struct TrapFrame {{ pub vector: u64 }}
    impl TrapFrame {{ pub fn vector_u8(&self) -> Option<u8> {{ u8::try_from(self.vector).ok() }} }}
}}
#[path = "{rpath(ROOT / "src/irq.rs")}"] pub mod irq;
'''
    source = source[:start] + irq + source[end:]
    source += f'''
#[path = "{rpath(ROOT / "src/acpi/mod.rs")}"] pub mod acpi;
#[path = "{rpath(ROOT / "src/apic.rs")}"] pub mod apic;
#[path = "{rpath(ROOT / "src/pic.rs")}"] pub mod pic;
#[path = "{rpath(ROOT / "src/ioapic.rs")}"] pub mod ioapic;
#[path = "{rpath(ROOT / "src/i2/mod.rs")}"] pub mod i2;
'''
    source += f'''
#[path = "{rpath(ROOT / "src/cpu.rs")}"] pub mod cpu;
'''
    source += f'''
pub mod nebula_interrupt_contract {{
    #[path = "{rpath(REPO / "Nebula-Kernel/Core/Interrupts/src/controller.rs")}"] mod controller;
    pub use controller::{{ControllerCapabilities, ControllerError, ControllerKind, InterruptController}};
    #[path = "{rpath(REPO / "Nebula-Kernel/Core/Interrupts/src/pic.rs")}"] mod pic;
    pub use pic::{{pic_eoi_plan, CASCADE, IRQ_COUNT, PIC_EOI, PIC1_CMD, PIC1_DATA, PIC2_CMD, PIC2_DATA}};
}}
'''
    return source

def build_test(workdir: pathlib.Path, name: str = "i2-tests") -> pathlib.Path:
    workdir.mkdir(parents=True, exist_ok=True)
    root = workdir / "i2_root.rs"
    root.write_text(prelude(), encoding="utf-8", newline="\n")
    exe = workdir / (name + (".exe" if os.name == "nt" else ""))
    subprocess.run([RUSTC, "--edition=2024", "--test", "-D", "warnings", str(root), "-o", str(exe)], check=True)
    return exe

def check_no_std(workdir: pathlib.Path) -> None:
    workdir.mkdir(parents=True, exist_ok=True)
    root = workdir / "i2_nostd.rs"
    root.write_text("#![no_std]\n" + prelude(), encoding="utf-8", newline="\n")
    subprocess.run([RUSTC, "--edition=2024", "--crate-type=lib", "--emit=metadata", "-D", "warnings",
                    str(root), "-o", str(workdir / "i2.rmeta")], check=True)
