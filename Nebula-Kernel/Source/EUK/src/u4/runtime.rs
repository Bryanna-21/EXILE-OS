//! U4 hardware glue (freestanding builds with `--u4` only).
//!
//! Sequence, all on the single BSP with interrupts off and the U2 kernel root active:
//!   1. `Bringup::begin`   - refuse unless the high-half root is live;
//!   2. preflight          - every trap-related object and every handler is proven, by virtual
//!                           address against the LIVE tables, to be mapped with the right rights;
//!   3. `traps::init_bsp(u64::MAX)` - existing loader. `u64::MAX` disables its identity-map
//!                           bound, which a high-half image cannot satisfy; step 2 replaces it;
//!   4. post-check         - the IDT/GDT/TSS are still mapped and an `int3` round-trips.
//! Nothing is loaded if step 2 fails. Every kernel fault stays fatal; U4 only names the cause.
use super::bringup::Bringup;
use super::handler_check::{validate_table, verify_executable};
use super::live_check::{count, verify_objects};
use super::region::RegionMap;
use super::trap_memory::TrapMemory;
use super::{diagnosis, report, Error};
use crate::u2::layout::DIRECT_MAP_BASE;
use crate::u2::segments::{read_linker_symbols, KernelSegments};
use crate::u3::{hw::DirectPhys, Geometry};
use core::sync::atomic::{AtomicBool, Ordering};

static mut MAP: Option<RegionMap> = None;
static ARMED: AtomicBool = AtomicBool::new(false);

pub struct Summary {
    pub objects: usize,
    pub pages: u64,
    pub handler_pages: u64,
}

pub fn armed() -> bool {
    ARMED.load(Ordering::Acquire)
}

/// # Safety
/// Ring 0, interrupts disabled, single CPU, `root` is the active kernel PML4 built by U2 with
/// the direct map present, and `init` has not been called before.
pub unsafe fn init(root: u64, geometry: Option<Geometry>) -> Result<Summary, Error> {
    let mut bringup = Bringup::begin(root != 0 && root % 4096 == 0)?;
    let segments = KernelSegments::from_symbols(&read_linker_symbols())?;
    let map = RegionMap::new(segments, geometry)?;

    let (idt, table) = crate::traps::idt_layout();
    let layout = crate::stacks::bsp_layout();
    let mut stacks = [("", 0u64, 0u64); 4];
    for (slot, (id, base, len)) in stacks.iter_mut().zip(layout.stacks.iter()) {
        *slot = (stack_name(*id), *base, *len);
    }
    let objects = TrapMemory::bsp(idt, layout.gdt, layout.tss, &stacks)?;

    validate_table(table, segments.text.start().get(), segments.text.end().get())?;
    let mem = DirectPhys;
    verify_objects(&mem, root, &objects)?;
    let handler_pages = verify_executable(&mem, root, table)?;
    bringup.preflight_passed()?;

    // SAFETY: preflight proved every object and handler is mapped correctly in the live tables;
    // remaining preconditions are this function's contract.
    unsafe { crate::traps::init_bsp(u64::MAX) }.map_err(|_| Error::HandlerTable)?;
    bringup.loaded()?;

    // The IDT/GDT/TSS must still be reachable after the load.
    verify_objects(&mem, root, &objects)?;

    // SAFETY: U4 preflight validated the live handler mappings, the IDT is loaded,
    // and the existing trap policy resumes #BP without modifying the saved frame.
    // Do not mark bring-up complete until this real exception returns.
    unsafe { core::arch::asm!("int3", options(nomem, nostack)) };
    bringup.exception_returned()?;

    // SAFETY: single CPU; written once before ARMED is set and read only from the trap path.
    unsafe { *(&raw mut MAP) = Some(map) };
    ARMED.store(true, Ordering::Release);
    let c = count(&objects);
    Ok(Summary { objects: c.objects, pages: c.pages, handler_pages })
}

fn stack_name(id: crate::stacks::StackId) -> &'static str {
    match id {
        crate::stacks::StackId::Kernel => "stack-kernel",
        crate::stacks::StackId::DoubleFault => "stack-df",
        crate::stacks::StackId::Nmi => "stack-nmi",
        crate::stacks::StackId::MachineCheck => "stack-mc",
    }
}

/// Called from the fatal trap path. Writes one diagnosis line to `out`; returns false when U4 is
/// not armed or the input is malformed (the caller still prints its own report).
pub fn diagnose_into(
    vector: u64,
    error_code: u64,
    cr2: u64,
    rip: u64,
    rsp: u64,
    out: &mut crate::traps::Report,
) -> bool {
    if !armed() || vector > 255 {
        return false;
    }
    // SAFETY: MAP is written before ARMED is released and never modified afterwards.
    let Some(map) = (unsafe { (*(&raw const MAP)).as_ref() }) else { return false };
    let Ok(d) = diagnosis::diagnose(map, diagnosis::FaultInput { vector: vector as u8, error_code, cr2, rip, rsp }) else {
        return false;
    };
    report::write_diagnosis(&d, out);
    true
}

pub const DIRECT: u64 = DIRECT_MAP_BASE;
