"""Compile J5 against the actual ACPI/MADT parser and minimal J4 type fixtures."""
from pathlib import Path
import os
import subprocess

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src" / "j5"
ACPI = ROOT / "src" / "acpi" / "mod.rs"
J4_STUBS = r"""
mod j4 {
    pub mod controller_kind { #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub enum ControllerKind{Pic8259,IoApic,LocalApic,MsiRemapping,Software,Unknown} }
    pub mod identity { #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub struct ControllerId(pub u64); #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub struct SourceId(pub u64); }
    pub mod source_kind { #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub enum SourceKind{LegacyLine,PciMsi,Platform,Software,Reserved} }
    pub mod capabilities { #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub struct Capabilities; }
}
"""

def compile_rust(output: Path, test: bool):
    output.mkdir(parents=True, exist_ok=True)
    harness = output / ("j5_tests.rs" if test else "j5_nostd.rs")
    acpi = '#[path = "' + str(ACPI) + '"] mod acpi;'
    j5 = '#[path = "' + str(SRC / "mod.rs") + '"] mod j5;'
    if test:
        harness.write_text(J4_STUBS + "\\n" + acpi + "\\n" + j5 + "\\n", encoding="utf-8")
        command = [os.environ.get("EUK_RUSTC", "rustc"), "--edition=2024", "--test", "-D", "warnings", "-A", "dead_code", str(harness), "-o", str(output / "j5-tests")]
    else:
        harness.write_text("#![no_std]\\n" + J4_STUBS + "\\n" + acpi.replace("mod acpi", "pub mod acpi") + "\\n" + j5.replace("mod j5", "pub mod j5") + "\\n", encoding="utf-8")
        command = [os.environ.get("EUK_RUSTC", "rustc"), "--edition=2024", "--crate-type=lib", "-D", "warnings", "-A", "dead_code", str(harness), "-o", str(output / "libj5_nostd.rlib")]
    subprocess.run(command, check=True, cwd=ROOT)
    return output / "j5-tests"
