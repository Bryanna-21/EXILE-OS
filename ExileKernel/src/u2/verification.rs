//! Post-build / post-transition verification (U2).
//!
//! Proves, by walking the REAL tables (never by trusting the plan), that: kernel text is
//! executable and not writable; rodata is neither writable nor executable; data, BSS and stack
//! are writable and not executable; the guard page is unmapped; no leaf anywhere is user-
//! accessible or writable+executable; the kernel image is reachable only through its own window
//! (no alias elsewhere); the direct map stays inside covered usable RAM; and the transitional
//! identity window is supervisor/NX and identity-mapped. `verify_plan` additionally detects any
//! entry that differs from what was planned (corruption).
use super::Error;
use super::direct_map::DirectMap;
use super::guard_pages::verify_unmapped;
use super::kernel_template::IdentityWindow;
use super::layout::{DIRECT_MAP_BASE, DIRECT_MAP_LIMIT, KERNEL_IMAGE_BASE, KERNEL_IMAGE_WINDOW};
use super::mapping_plan::MappingPlan;
use super::ranges::PAGE;
use super::segments::KernelSegments;
use super::table_walk::{scan_leaves, translate};
use crate::d5_address_space::PhysMem;
use crate::range::PhysRange;
use crate::virt_addr::VirtRange;

const SCAN_BUDGET: u64 = 1 << 22;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Report {
    pub text_pages: u64,
    pub rodata_pages: u64,
    pub data_pages: u64,
    pub stack_pages: u64,
    pub guard_pages: u64,
    pub upper_leaves: u64,
    pub window_leaves: u64,
}

pub struct Expect<'a, const N: usize> {
    pub segments: &'a KernelSegments,
    pub direct: &'a DirectMap<N>,
    pub window: Option<&'a IdentityWindow>,
}

fn check_segment<M: PhysMem>(
    mem: &M,
    root: u64,
    seg: &KernelSegments,
    r: VirtRange,
    writable: bool,
    exec: bool,
) -> Result<u64, Error> {
    let mut va = r.start().get();
    let mut n = 0;
    while va < r.end().get() {
        let leaf = translate(mem, root, va).map_err(|e| {
            if e == Error::NotMapped {
                Error::Mismatch
            } else {
                e
            }
        })?;
        if leaf.phys != seg.phys_of(va)? {
            return Err(Error::Mismatch);
        }
        if leaf.any_user || leaf.writable != writable || leaf.executable() != exec {
            return Err(Error::PermissionViolation);
        }
        va += PAGE;
        n += 1;
    }
    Ok(n)
}

/// Full structural verification of a kernel root.
pub fn verify_kernel_space<M: PhysMem, const N: usize>(
    mem: &M,
    root: u64,
    e: &Expect<'_, N>,
) -> Result<Report, Error> {
    let seg = e.segments;
    let mut rep = Report::default();
    rep.text_pages = check_segment(mem, root, seg, seg.text, false, true)?;
    rep.rodata_pages = check_segment(mem, root, seg, seg.rodata, false, false)?;
    rep.data_pages = check_segment(mem, root, seg, seg.data, true, false)?;
    rep.stack_pages = check_segment(mem, root, seg, seg.stack, true, false)?;
    rep.guard_pages = verify_unmapped(mem, root, [seg.guard])?;

    let image = PhysRange::new(seg.phys_start, seg.phys_end)?;
    // Upper half: every leaf supervisor-only, never W+X, and only in known places.
    rep.upper_leaves = scan_leaves(mem, root, 256, 512, SCAN_BUDGET, |va, l| {
        if l.any_user {
            return Err(Error::UserPermission);
        }
        if l.writable && !l.nx {
            return Err(Error::WriteExecute);
        }
        let span = PhysRange::new(l.page_base, l.page_base + l.page_size)?;
        #[cfg(euk_smp)]
        let apic_window = va == crate::smp::local_apic::U2_LOCAL_APIC_MMIO_VIRT_BASE
            && l.page_base == crate::smp::local_apic::U2_LOCAL_APIC_MMIO_PHYS_BASE
            && l.page_size == 2 * 1024 * 1024
            && l.writable
            && l.nx;
        #[cfg(not(euk_smp))]
        let apic_window = false;
        if apic_window {
            // Supervisor-only, writable, NX device mapping inherited by every process root.
        } else if va >= KERNEL_IMAGE_BASE && va < KERNEL_IMAGE_BASE + KERNEL_IMAGE_WINDOW {
            if l.page_size != PAGE
                || l.page_base != va - KERNEL_IMAGE_BASE
                || !image.contains(&span)
            {
                return Err(Error::Mismatch);
            }
        } else if va >= DIRECT_MAP_BASE && va < DIRECT_MAP_BASE + DIRECT_MAP_LIMIT {
            if l.page_base != va - DIRECT_MAP_BASE || !e.direct.covers(l.page_base, l.page_size) {
                return Err(Error::PhysUnsafe);
            }
            if span.overlaps(&image) {
                return Err(Error::PermissionViolation); // writable alias of the kernel image
            }
        } else {
            return Err(Error::Mismatch);
        }
        Ok(())
    })?;
    // Lower half: nothing at all unless the transitional window was requested.
    let win = e.window;
    rep.window_leaves = scan_leaves(mem, root, 0, 256, SCAN_BUDGET, |va, l| {
        let Some(w) = win else {
            return Err(Error::UserHalf);
        };
        const AP_TRAMPOLINE_BASE: u64 = 0x8000;
        let ap_trampoline = cfg!(euk_smp)
            && va == AP_TRAMPOLINE_BASE
            && l.page_base == AP_TRAMPOLINE_BASE
            && l.page_size == PAGE
            && !l.writable
            && l.executable();
        if l.any_user || (!l.nx && !ap_trampoline) {
            return Err(Error::PermissionViolation);
        }
        let span = PhysRange::new(l.page_base, l.page_base + l.page_size)?;
        const APIC_MMIO_BASE: u64 = 0xFEE0_0000;
        let apic_window =
            va == APIC_MMIO_BASE && l.page_base == APIC_MMIO_BASE && l.page_size == 2 * 1024 * 1024;
        if va != l.page_base
            || (!apic_window && l.page_base + l.page_size > w.limit)
            || span.overlaps(&w.exclude)
        {
            return Err(Error::Mismatch);
        }
        if va == 0 {
            return Err(Error::Mismatch); // page 0 must stay unmapped
        }
        Ok(())
    })?;
    Ok(rep)
}

/// Every planned page must translate to exactly the planned frame with exactly the planned
/// permissions: detects any later corruption of an entry.
pub fn verify_plan<M: PhysMem, const N: usize>(
    mem: &M,
    root: u64,
    plan: &MappingPlan<N>,
) -> Result<u64, Error> {
    let mut checked = 0;
    for m in plan.iter() {
        let n = m.virt.len() / PAGE;
        for i in 0..n {
            let va = m.virt.start().get() + i * PAGE;
            let leaf = translate(mem, root, va).map_err(|e| {
                if e == Error::NotMapped {
                    Error::Mismatch
                } else {
                    e
                }
            })?;
            if leaf.phys != m.phys + i * PAGE {
                return Err(Error::Mismatch);
            }
            if leaf.user || leaf.writable != m.perms.write || leaf.executable() != m.perms.execute {
                return Err(Error::Mismatch);
            }
            checked += 1;
        }
    }
    Ok(checked)
}
