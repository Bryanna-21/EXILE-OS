#!/usr/bin/env python3
"""Mission G2 host tests/no_std metadata check; privileged hardware is never executed."""
import os
import pathlib
import shutil
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
def host_toolchain():
    rustc = os.environ.get("EUK_HOST_RUSTC")
    linker = os.environ.get("EUK_HOST_LINKER")

    if os.environ.get("MSYSTEM"):
        if not rustc:
            rustc = subprocess.run(
                [
                    "rustup", "which", "--toolchain",
                    "1.91.1-x86_64-pc-windows-gnu", "rustc",
                ],
                check=True, capture_output=True, text=True,
            ).stdout.strip()

        if not linker:
            linker = shutil.which("x86_64-w64-mingw32-gcc")

        if not linker:
            raise RuntimeError("MinGW GCC linker was not found")

        cygpath = shutil.which("cygpath")
        if cygpath:
            rustc = subprocess.run(
                [cygpath, "-u", rustc],
                check=True, capture_output=True, text=True,
            ).stdout.strip()
            linker = subprocess.run(
                [cygpath, "-u", linker],
                check=True, capture_output=True, text=True,
            ).stdout.strip()

    return rustc or "rustc", linker


RUSTC, LINKER = host_toolchain()
G2 = ROOT / "src" / "g2"

# These are narrow dependency facades for interfaces owned by the kernel. The
# G2 modules under test are the exact production files; only hardware/VM edges
# are modeled, so host tests cannot dereference MMIO or issue port I/O.
PRELUDE = r'''
#![allow(dead_code)]
mod e2 { pub mod device_id { #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub enum BusKind { Pci } #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub struct DeviceId(pub u64); impl DeviceId { pub fn new(_:BusKind,_:u16,a:u32,_:u32)->Result<Self,()>{Ok(Self(u64::from(a))) } } } }
mod pci {
    #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub enum BarKind { IoPort, Memory32, MemoryBelow1M, Memory64 }
    #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub struct BarInfo { pub base:u64, pub kind:BarKind, pub prefetchable:bool }
    pub struct PciFunction { pub bars:[Option<BarInfo>;6] }

    pub const PCI_COMMAND_IO_SPACE:u16 = 1 << 0;
    pub const PCI_COMMAND_MEMORY_SPACE:u16 = 1 << 1;
    pub const PCI_COMMAND_BUS_MASTER:u16 = 1 << 2;
    #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub enum ConfigError { InvalidDevice, InvalidOffset, InvalidWidth, Backend }
    pub trait ConfigPortAccess {
        fn read8(&mut self,b:u8,d:u8,f:u8,o:u16)->Result<u8,ConfigError>;
        fn read16(&mut self,b:u8,d:u8,f:u8,o:u16)->Result<u16,ConfigError>;
        fn read32(&mut self,b:u8,d:u8,f:u8,o:u16)->Result<u32,ConfigError>;
        fn write8(&mut self,b:u8,d:u8,f:u8,o:u16,v:u8)->Result<(),ConfigError>;
        fn write16(&mut self,b:u8,d:u8,f:u8,o:u16,v:u16)->Result<(),ConfigError>;
        fn write32(&mut self,b:u8,d:u8,f:u8,o:u16,v:u32)->Result<(),ConfigError>;
    }
    pub struct ConfigMechanism1<P:ConfigPortAccess> { io:P }
    impl<P:ConfigPortAccess> ConfigMechanism1<P> {
        pub fn new(io:P)->Self { Self { io } }
        pub fn read_word(&mut self,b:u8,d:u8,f:u8,o:u16)->Result<u16,ConfigError> { self.io.read16(b,d,f,o) }
        pub fn write_word(&mut self,b:u8,d:u8,f:u8,o:u16,v:u16)->Result<(),ConfigError> { self.io.write16(b,d,f,o,v) }
        pub fn read_dword(&mut self,b:u8,d:u8,f:u8,o:u16)->Result<u32,ConfigError> { self.io.read32(b,d,f,o) }
        pub fn write_dword(&mut self,b:u8,d:u8,f:u8,o:u16,v:u32)->Result<(),ConfigError> { self.io.write32(b,d,f,o,v) }
        pub fn into_io(self)->P { self.io }
    }
}
mod dma {
    #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub enum DmaError { InvalidConstraints,ZeroLength,Overflow,Unaligned,AddressLimit,BoundaryCrossed,NotOwned }
    #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub struct DmaRegion { pub physical:u64,pub length:u64 }
    #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub struct DmaConstraints { pub alignment:u64,pub max_address:u64,pub boundary:u64 }
    impl DmaConstraints {
        pub fn validate(self)->Result<(),DmaError>{
            if self.alignment==0 || !self.alignment.is_power_of_two() || (self.boundary!=0 && !self.boundary.is_power_of_two()){return Err(DmaError::InvalidConstraints)}
            Ok(())
        }
        pub fn check(self,r:DmaRegion)->Result<(),DmaError>{
            self.validate()?;
            if self.alignment==0 || !self.alignment.is_power_of_two() || (self.boundary!=0 && !self.boundary.is_power_of_two()){return Err(DmaError::InvalidConstraints)}
            if r.length==0{return Err(DmaError::ZeroLength)} if r.physical%self.alignment!=0{return Err(DmaError::Unaligned)}
            let end=r.physical.checked_add(r.length-1).ok_or(DmaError::Overflow)?;
            if end>self.max_address{return Err(DmaError::AddressLimit)}
            if self.boundary!=0 && r.physical/self.boundary!=end/self.boundary{return Err(DmaError::BoundaryCrossed)} Ok(())
        }
    }
}
mod virt_addr {
 pub struct VirtAddr(u64);
 impl VirtAddr { pub fn new(v:u64)->Result<Self,()> {let h=v>>48;let s=(v>>47)&1;if (s==0&&h==0)||(s==1&&h==0xffff){Ok(Self(v))}else{Err(())}} pub fn checked_add(self,n:u64)->Result<Self,()>{Self::new(self.0.checked_add(n).ok_or(())?)} }
 pub struct VirtRange;
 impl VirtRange { pub fn from_len(a:VirtAddr,n:u64)->Result<Self,()>{if n==0{return Err(())}let end=a.checked_add(n)?;let _=end;Ok(Self)} }
}
mod page_perms { #[derive(Clone,Copy)] pub struct Perms {pub read:bool,pub write:bool,pub execute:bool,pub user:bool} }
mod e3 {
 pub mod vm {
  #[derive(Debug,Clone,Copy)] pub enum VmError { Mock }
  #[derive(Debug,Clone,Copy)] pub enum MapOwnership { Borrowed }
  pub mod entry { #[derive(Debug,Clone,Copy)] pub struct UncachedPatConfigured; }
  pub mod frame_source { pub trait FrameSource {} }
  pub mod backend { pub trait PageTableMemory {} }
  pub mod tlb { pub trait TlbInvalidator {} }
  pub struct PageTableVm<F,B,T,const A:usize,const C:usize>(pub core::marker::PhantomData<(F,B,T)>);
  impl<F,B,T,const A:usize,const C:usize> PageTableVm<F,B,T,A,C> {
   pub fn map_4k(&mut self,_:u64,_:u64,_:crate::page_perms::Perms,_:MapOwnership)->Result<(),VmError>{Ok(())}
   pub fn map_4k_device(&mut self,_:u64,_:u64,_:crate::page_perms::Perms,_:MapOwnership,_:&entry::UncachedPatConfigured)->Result<(),VmError>{Ok(())}
   pub fn unmap_4k(&mut self,_:u64)->Result<(),VmError>{Ok(())}
  }
 }
}
'''
MODULES = ["resource.rs", "bar.rs", "registry.rs", "bar_probe.rs", "mmio.rs", "dma.rs", "activation.rs", "mock.rs", "tests.rs"]

def rust_source_path(path: pathlib.Path) -> str:
    """Return a path understood by Windows rustc when Python runs under MSYS2."""
    resolved = str(path.resolve())
    cygpath = shutil.which("cygpath")
    if cygpath:
        return subprocess.run(
            [cygpath, "-m", resolved], check=True,
            capture_output=True, text=True,
        ).stdout.strip()
    return pathlib.Path(resolved).as_posix()


def module_decls():
    return "\n".join(
        f'#[path = r#"{rust_source_path(G2 / name)}"#] mod {name[:-3]};'
        for name in MODULES
    )

with tempfile.TemporaryDirectory(prefix="euk-g2-") as td:
    td = pathlib.Path(td)
    root = td / "host.rs"
    root.write_text(PRELUDE + "\nmod g2 {\n" + module_decls() + "\n}\n", encoding="utf-8")
    exe = td / ("g2-tests.exe" if (os.name == "nt" or os.environ.get("MSYSTEM")) else "g2-tests")
    compile_args = [RUSTC, "--edition=2024", "--test", "-D", "warnings"]
    if LINKER:
        compile_args.extend(["-C", f"linker={LINKER}"])
    compile_args.extend([str(root), "-o", str(exe)])

    rust_env = os.environ.copy()
    rust_env["TMP"] = str(td)
    rust_env["TEMP"] = str(td)
    rust_env["TMPDIR"] = str(td)

    subprocess.run(compile_args, check=True, env=rust_env)
    subprocess.run([str(exe), "--test-threads=1"], check=True)

    # Compile all production G2 modules without std. Test-only mocks and test module
    # are omitted, while the concrete E3 adapter is still type-checked.
    nostd = td / "nostd.rs"
    names = [n for n in MODULES if n not in ("mock.rs", "tests.rs")]
    decls = "\n".join(f'#[path = r#"{rust_source_path(G2 / n)}"#] mod {n[:-3]};' for n in names)
    nostd.write_text(
        "#![no_std]\n" + PRELUDE + "\nmod g2 {\n" + decls + "\n}\n",
        encoding="utf-8",
    )
    subprocess.run(
        [RUSTC, "--edition=2024", "--crate-type=lib", "--emit=metadata",
         "-D", "warnings", str(nostd), "-o", str(td / "g2.rmeta")],
        check=True, env=rust_env,
    )
print("G2 host tests and no_std metadata check passed.")
