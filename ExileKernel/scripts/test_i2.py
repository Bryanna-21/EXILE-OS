#!/usr/bin/env python3
"""Compile and run the production I2 modules against inert host hardware interfaces."""
import os, pathlib, shutil, subprocess, tempfile
ROOT = pathlib.Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
RUSTC = os.environ.get("EUK_HOST_RUSTC") or shutil.which("rustc") or "rustc"
def path(p):
    return str(p.resolve()).replace("\\", "\\\\").replace('"', '\\"')
def prelude(no_std=False):
    prefix = "#![no_std]\n" if no_std else ""
    return prefix + f'''#![allow(dead_code)]
pub mod frame {{ pub struct TrapFrame; }}
pub mod irq {{
    #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum VectorClass {{ Exception, Legacy, Dynamic, Reserved, Spurious }}
    pub const fn classify_vector(v:u8)->VectorClass{{match v{{0..=0x1f=>VectorClass::Exception,0x20..=0x2f=>VectorClass::Legacy,0x30..=0xef=>VectorClass::Dynamic,0xf0..=0xfe=>VectorClass::Reserved,_=>VectorClass::Spurious}}}}
    #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub enum HandlerResult{{Handled,NotHandled}}
    pub type Handler=fn(u8,usize)->HandlerResult;
    #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub struct Owner(u32);
    impl Owner{{pub const fn new(v:u32)->Option<Self>{{if v==0{{None}}else{{Some(Self(v))}}}}pub const fn id(self)->u32{{self.0}}}}
    #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub enum ControllerError{{InvalidVector,Unsupported,NotInitialized}}
    pub trait InterruptController{{fn name(&self)->&'static str;fn is_spurious(&mut self,v:u8)->bool;fn eoi(&mut self,v:u8);fn mask(&mut self,v:u8)->Result<(),ControllerError>;fn unmask(&mut self,v:u8)->Result<(),ControllerError>;}}
    #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub enum Outcome{{Handled,Unhandled,Spurious,NotAnIrq,BadFrame}}
    pub struct IrqTable { owners:[core::sync::atomic::AtomicU32;256] }
    impl IrqTable {
        pub const fn new()->Self { Self { owners:[const { core::sync::atomic::AtomicU32::new(0) };256] } }
        pub fn register(&self,v:u8,o:Owner,_:Handler,_:usize)->Result<(),()> {
            self.owners[v as usize].compare_exchange(0,o.id(),core::sync::atomic::Ordering::AcqRel,core::sync::atomic::Ordering::Acquire).map(|_|()).map_err(|_|())
        }
        pub fn deregister(&self,v:u8,o:Owner)->Result<(),()> {
            self.owners[v as usize].compare_exchange(o.id(),0,core::sync::atomic::Ordering::AcqRel,core::sync::atomic::Ordering::Acquire).map(|_|()).map_err(|_|())
        }
        pub fn owner_of(&self,v:u8)->Option<Owner> { Owner::new(self.owners[v as usize].load(core::sync::atomic::Ordering::Acquire)) }
    }
    pub fn dispatch_frame<C:InterruptController+?Sized>(_:&IrqTable,_:&mut C,_:&crate::frame::TrapFrame)->Outcome{{Outcome::NotAnIrq}}
}}
pub mod i1 {{pub mod types{{#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub struct HolderId(core::num::NonZeroU32);impl HolderId{{pub fn new(v:u32)->Option<Self>{{core::num::NonZeroU32::new(v).map(Self)}}pub const fn get(self)->u32{{self.0.get()}}}}}}}}
pub mod e2 {{#[path="{path(SRC / 'e2/device_id.rs')}"]pub mod device_id;}}
pub mod g3 {{pub mod policy{{#[derive(Debug,Clone,Copy)]pub enum Operation{{PlanInterrupt}}pub fn authorize(_:Operation)->Result<(),()>{{Ok(())}}}}}}
pub mod smp {{#[path="{path(SRC / 'smp/msi.rs')}"]pub mod msi;}}
pub mod acpi {{pub mod madt{{#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub enum Polarity{{ActiveHigh,ActiveLow}}#[derive(Debug,Clone,Copy,PartialEq,Eq)]pub enum Trigger{{Edge,Level}}}}}}
pub mod apic {{pub trait ApicRegs{{}}pub trait Mmio{{}}}}
pub mod pic {{pub trait PortIo{{}}pub struct Pic<P:PortIo>(P);impl<P:PortIo> Pic<P>{{pub fn base(&self)->u8{{0x20}}pub fn mask_irq(&mut self,_:u8)->Result<(),()>{{Ok(())}}pub fn unmask_irq(&mut self,_:u8)->Result<(),()>{{Ok(())}}}}}}
pub mod ioapic {{
    use crate::{{acpi::madt,apic,irq}};
    #[derive(Debug,Clone,Copy)]pub struct Rte{{pub vector:u8,pub dest:u8,pub polarity:madt::Polarity,pub trigger:madt::Trigger}}
    impl Rte{{pub fn fixed(vector:u8,dest:u8,polarity:madt::Polarity,trigger:madt::Trigger,_:bool)->Self{{Self{{vector,dest,polarity,trigger}}}}pub fn encode(&self)->(u32,u32){{(self.vector as u32,self.dest as u32)}}pub fn decode(lo:u32,hi:u32)->Self{{Self{{vector:lo as u8,dest:hi as u8,polarity:madt::Polarity::ActiveHigh,trigger:madt::Trigger::Edge}}}}}}
    pub struct ApicController<R:apic::ApicRegs,M:apic::Mmio>(core::marker::PhantomData<(R,M)>);
    impl<R:apic::ApicRegs,M:apic::Mmio> ApicController<R,M>{{pub fn route_gsi(&mut self,_:u32,_:u8,_:u8,_:madt::Polarity,_:madt::Trigger)->Result<(),()>{{Ok(())}}pub fn unroute_gsi(&mut self,_:u32)->Result<(),()>{{Ok(())}}}}
    impl<R:apic::ApicRegs,M:apic::Mmio> irq::InterruptController for ApicController<R,M>{{fn name(&self)->&'static str{{"stub"}}fn is_spurious(&mut self,_:u8)->bool{{false}}fn eoi(&mut self,_:u8){{}}fn mask(&mut self,_:u8)->Result<(),irq::ControllerError>{{Ok(())}}fn unmask(&mut self,_:u8)->Result<(),irq::ControllerError>{{Ok(())}}}}
}}
#[path="{path(SRC / 'i2/mod.rs')}"] pub mod i2;
'''
with tempfile.TemporaryDirectory(prefix="euk-i2-host-") as tmp:
    work = pathlib.Path(tmp)
    root = work / "i2_root.rs"
    root.write_text(prelude(), encoding="utf-8")
    exe = work / ("i2-tests.exe" if os.name == "nt" else "i2-tests")
    subprocess.run([RUSTC, "--edition=2024", "--test", "-D", "warnings", str(root), "-o", str(exe)], check=True)
    listing = subprocess.run([str(exe), "--list", "--format=terse"], check=True, capture_output=True, text=True).stdout.splitlines()
    count = sum(line.endswith(": test") for line in listing)
    if count < 20:
        raise SystemExit(f"Expected at least 20 I2 tests, found {count}")
    run = subprocess.run([str(exe), "--test-threads=1"], capture_output=True, text=True)
    print(run.stdout, end="")
    if run.returncode:
        print(run.stderr, end="")
        raise SystemExit("I2 host tests FAILED")
    nostd = work / "i2_nostd.rs"
    nostd.write_text(prelude(no_std=True), encoding="utf-8")
    subprocess.run([RUSTC, "--edition=2024", "--crate-type=lib", "--emit=metadata", "-D", "warnings", str(nostd), "-o", str(work / "i2.rmeta")], check=True)
print(f"I2 host tests passed ({count} tests); no_std warnings-denied check passed.")
