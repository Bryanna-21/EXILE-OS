"""Compile the actual J5 source with minimal ACPI/J4 type fixtures."""
from pathlib import Path
import os
import subprocess

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src" / "j5"

STUBS = r'''
#![allow(dead_code)]
mod acpi {
    pub mod madt {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Polarity { ActiveHigh, ActiveLow }
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Trigger { Edge, Level }
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct CpuEntry { pub acpi_id:u32, pub apic_id:u32, pub enabled:bool, pub online_capable:bool, pub x2apic:bool }
        impl CpuEntry { pub const EMPTY:Self=Self{acpi_id:0,apic_id:0,enabled:false,online_capable:false,x2apic:false}; }
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct IoApicEntry { pub id:u8, pub address:u32, pub gsi_base:u32 }
        impl IoApicEntry { pub const EMPTY:Self=Self{id:0,address:0,gsi_base:0}; }
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct SourceOverride { pub bus:u8, pub source:u8, pub gsi:u32, pub polarity:Option<Polarity>, pub trigger:Option<Trigger> }
        impl SourceOverride { pub const EMPTY:Self=Self{bus:0,source:0,gsi:0,polarity:None,trigger:None}; }
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct LapicNmi { pub acpi_id:u32, pub lint:u8, pub polarity:Option<Polarity>, pub trigger:Option<Trigger> }
        impl LapicNmi { pub const EMPTY:Self=Self{acpi_id:0,lint:0,polarity:None,trigger:None}; }
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct Madt {
            pub lapic_address:u64, pub flags:u32, pub lapic_address_overridden:bool,
            pub cpus:[CpuEntry;64], pub cpu_count:usize,
            pub ioapics:[IoApicEntry;8], pub ioapic_count:usize,
            pub overrides:[SourceOverride;16], pub override_count:usize,
            pub nmis:[LapicNmi;16], pub nmi_count:usize, pub unsupported_entries:u32,
        }
        impl Madt {
            pub fn cpus(&self)->&[CpuEntry]{&self.cpus[..self.cpu_count]}
            pub fn ioapics(&self)->&[IoApicEntry]{&self.ioapics[..self.ioapic_count]}
            pub fn overrides(&self)->&[SourceOverride]{&self.overrides[..self.override_count]}
            pub fn nmis(&self)->&[LapicNmi]{&self.nmis[..self.nmi_count]}
        }
    }
}
mod j4 {
    pub mod controller_kind { #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub enum ControllerKind{Pic8259,IoApic,LocalApic,MsiRemapping,Software,Unknown} }
    pub mod identity { #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub struct ControllerId(pub u64); #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub struct SourceId(pub u64); }
    pub mod source_kind { #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub enum SourceKind{LegacyLine,PciMsi,Platform,Software,Reserved} }
    pub mod capabilities { #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub struct Capabilities; }
}
'''
def compile_rust(output: Path, test: bool):
    output.mkdir(parents=True, exist_ok=True)
    harness = output / ("j5_tests.rs" if test else "j5_nostd.rs")
    harness.write_text(STUBS + "\n#[path = \"" + str(SRC / "mod.rs") + "\"] mod j5;\n", encoding="utf-8")
    command = [os.environ.get("EUK_RUSTC","rustc"), "--edition=2024", "-D", "warnings", "-A", "dead_code"]
    if test:
        command += ["--test", str(harness), "-o", str(output / "j5-tests")]
    else:
        command += ["--crate-type=lib", "-o", str(output / "libj5_nostd.rlib")]
        harness.write_text("#![no_std]\n" + STUBS + "\n#[path = \"" + str(SRC / "mod.rs") + "\"] pub mod j5;\n", encoding="utf-8")
    subprocess.run(command, check=True, cwd=ROOT)
    return output / "j5-tests"
